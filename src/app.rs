use crate::{bridge, single};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};
use std::{
    collections::HashMap,
    fmt::{self, Display},
    panic::{AssertUnwindSafe, catch_unwind},
    path::PathBuf,
    process::ExitCode,
    sync::{LazyLock, Mutex, MutexGuard, PoisonError, mpsc},
    time::Duration,
};

/// Words for the user. Anything with words of its own turns into one with `?`.
#[derive(Debug, Clone, PartialEq)]
pub struct Error(pub String);
pub type Result<T = ()> = std::result::Result<T, Error>;
impl<E: Display> From<E> for Error {
    fn from(e: E) -> Self {
        Self(e.to_string())
    }
}
impl fmt::Display for Wrapped<'_> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.0.0)
    }
}
/// An `Error` to print. It is no `Display` itself, or `?` would not know which way to go.
struct Wrapped<'a>(&'a Error);

type Command = Box<dyn FnMut(&Handle, Value) -> Result<Value> + Send>;
type Watcher = Box<dyn FnMut(&Handle, Value) + Send>;
type Act<T> = Box<dyn FnMut(&Handle, T) + Send>;
type Once = Box<dyn FnOnce(&Handle) + Send>;
enum Job {
    Call { id: u64, name: String, args: Value },
    Written { name: String, value: Value },
    Opened(Vec<String>),
    Changed(PathBuf),
}

#[derive(Default)]
struct Shared {
    state: Mutex<Map<String, Value>>,
    jobs: Mutex<Option<mpsc::Sender<Job>>>,
    begin: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// What was said before there was a window to say it to.
    early: Mutex<Option<Vec<[String; 3]>>>,
}
static SHARED: LazyLock<Shared> = LazyLock::new(|| Shared { early: Mutex::new(Some(vec![])), ..Default::default() });

/// What one thread left behind when it panicked is still plain data.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn post(what: &str, name: &str, value: &Value) {
    let mut early = lock(&SHARED.early);
    match &mut *early {
        Some(all) => all.push([what.into(), name.into(), value.to_string()]),
        None => bridge::post(what, name, &value.to_string()),
    }
}

fn plain(v: impl Serialize) -> Value {
    serde_json::to_value(v).unwrap_or_else(|e| panic!("Rt can only show what fits JSON: {e}"))
}

/// The window, from anywhere: clone it into threads and keep it.
#[derive(Clone)]
pub struct Handle(());

impl Handle {
    /// `Rt.state.<name>` in QML. What is bound to it changes at once.
    pub fn set(&self, name: &str, value: impl Serialize) {
        let value = plain(value);
        let mut state = lock(&SHARED.state);
        if state.get(name) != Some(&value) {
            post("state", name, &value); // while locked: so that the last one in is the last one shown
            state.insert(name.into(), value);
        }
    }

    pub fn get<T: DeserializeOwned>(&self, name: &str) -> Result<T> {
        let value = lock(&SHARED.state).get(name).cloned().unwrap_or_default();
        serde_json::from_value(value).map_err(|e| Error(format!("{name}: {e}")))
    }

    /// `Rt.lists.<name>`: a model of objects, for views and repeaters. Rows with
    /// the same `key` stay where they are, or move, instead of being made anew.
    pub fn list(&self, name: &str, key: &str, rows: impl Serialize) {
        post("list", name, &json!([key, plain(rows)]));
    }

    /// Arrives as the signal `said(name, data)` of `Rt`.
    pub fn emit(&self, name: &str, data: impl Serialize) {
        post("event", name, &plain(data));
    }

    /// These files and folders from now on, instead of those before. `changed`
    /// hears of each one that is written, replaced, made or removed.
    pub fn follow<P: Into<PathBuf>>(&self, paths: impl IntoIterator<Item = P>) {
        let all: Vec<PathBuf> = paths.into_iter().map(Into::into).collect();
        post("follow", "", &json!(all));
    }

    pub fn quit(&self, code: u8) {
        post("quit", "", &json!(code));
    }
}

/// See `qml!`.
pub struct Qml {
    #[doc(hidden)]
    pub load: fn(),
    #[doc(hidden)]
    pub folder: &'static str,
}

pub struct App {
    id: String,
    title: String,
    icon: String,
    handle: Handle,
    commands: HashMap<String, Command>,
    watchers: HashMap<String, Watcher>,
    start: Vec<Once>,
    finish: Vec<Once>,
    opened: Option<Act<Vec<String>>>,
    changed: Option<Act<PathBuf>>,
}

impl App {
    /// `id` is the name of the desktop file, such as `org.example.Notes`.
    pub fn new(id: &str, title: &str) -> Self {
        Self { id: id.into(), title: title.into(), icon: String::new(), handle: Handle(()), commands: HashMap::new(), watchers: HashMap::new(), start: vec![], finish: vec![], opened: None, changed: None }
    }

    /// A file in the program, such as `qml/icon.svg`.
    pub fn icon(mut self, path: &str) -> Self {
        self.icon = path.into();
        self
    }

    /// What `Rt.state.<name>` is at first. QML may write it as well.
    pub fn state(self, name: &str, value: impl Serialize) -> Self {
        self.handle.set(name, value);
        self
    }

    pub fn list(self, name: &str, key: &str, rows: impl Serialize) -> Self {
        self.handle.list(name, key, rows);
        self
    }

    /// Runs now, before there is a window: for what it shall not be seen without.
    pub fn begin(self, act: impl FnOnce(&Handle)) -> Self {
        act(&self.handle);
        self
    }

    /// `Rt.call(name, args)` in QML, which answers a promise. Commands run one
    /// after another on a thread of their own: they need no locks, and the
    /// window never waits. For long work start a thread with a clone of `rt`.
    pub fn on<A: DeserializeOwned, R: Serialize>(mut self, name: &str, mut act: impl FnMut(&Handle, A) -> Result<R> + Send + 'static) -> Self {
        let act: Command = Box::new(move |rt, args| {
            let args = serde_json::from_value(args).map_err(|e| Error(format!("wrong arguments: {e}")))?;
            act(rt, args).map(plain)
        });
        assert!(self.commands.insert(name.into(), act).is_none(), "there are two commands '{name}'");
        self
    }

    /// When QML writes `Rt.state.<name>`. Not for what Rust sets itself.
    pub fn watch<T: DeserializeOwned>(mut self, name: &str, mut act: impl FnMut(&Handle, T) + Send + 'static) -> Self {
        let own = name.to_owned();
        let act: Watcher = Box::new(move |rt, value| match serde_json::from_value(value) {
            Ok(v) => act(rt, v),
            Err(e) => eprintln!("Rt: {own}: {e}"),
        });
        self.watchers.insert(name.into(), act);
        self
    }

    /// Runs before any command, on their thread.
    pub fn start(mut self, act: impl FnOnce(&Handle) + Send + 'static) -> Self {
        self.start.push(Box::new(act));
        self
    }

    /// Runs when the window has closed and every command before it is done.
    /// The place to save what is not saved yet; it has five seconds.
    pub fn finish(mut self, act: impl FnOnce(&Handle) + Send + 'static) -> Self {
        self.finish.push(Box::new(act));
        self
    }

    /// One window for each user. `act` gets the words after the program's name,
    /// now and each time it is started again: that second program hands them over
    /// and ends, and this window comes to the front. A path among them counts
    /// from where the second one was started.
    pub fn opened(mut self, act: impl FnMut(&Handle, Vec<String>) + Send + 'static) -> Self {
        self.opened = Some(Box::new(act));
        self
    }

    /// One of the files in `Handle::follow` changed. Not a loop: Qt is told by
    /// the system, and several writes at once are one change.
    pub fn changed(mut self, act: impl FnMut(&Handle, PathBuf) + Send + 'static) -> Self {
        self.changed = Some(Box::new(act));
        self
    }

    /// Shows `Main.qml` and stays until it is closed.
    ///
    /// Built for debugging it reads the folder itself and shows every change
    /// when it is saved. `RT_SHOT=file.png`, `RT_SCRIPT` and `RT_WAIT` are for
    /// tests: lines of script in the window, a picture, and the end.
    pub fn run(self, qml: Qml) -> ExitCode {
        let var = |k: &str| std::env::var(k).unwrap_or_default();
        let words: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
        // A test never joins the window somebody is working in.
        let test = !var("RT_SHOT").is_empty() || !var("RT_SCRIPT").is_empty();
        if self.opened.is_some() && !test {
            match single::claim(&self.id, &words) {
                single::Place::Handed => return ExitCode::SUCCESS,
                single::Place::First(at) => {
                    if let Some(at) = at {
                        single::listen(at, |words, token| {
                            hand(Job::Opened(words));
                            post("raise", "", &json!(token));
                        });
                    }
                }
            }
        }
        (qml.load)();
        let folder = if cfg!(debug_assertions) && std::path::Path::new(qml.folder).join("Main.qml").is_file() { qml.folder } else { "" };
        let (send, jobs) = mpsc::channel();
        *lock(&SHARED.jobs) = Some(send);
        let options = {
            // Later words wait in Qt's own queue, which begins with the window.
            let mut early = lock(&SHARED.early);
            json!({ "id": self.id, "title": self.title, "icon": self.icon, "folder": folder, "first": early.take().unwrap_or_default(),
                "script": var("RT_SCRIPT"), "shot": var("RT_SHOT"), "wait": var("RT_WAIT").parse().unwrap_or(1500), "step": var("RT_STEP").parse().unwrap_or(400) })
        };
        let mut worker = Worker { handle: self.handle, commands: self.commands, watchers: self.watchers, opened: self.opened, changed: self.changed };
        let (start, finish) = (self.start, self.finish);
        let (end, ended) = mpsc::channel();
        *lock(&SHARED.begin) = Some(Box::new(move || {
            for act in start {
                act(&worker.handle);
            }
            worker.take(Job::Opened(words));
            for job in jobs {
                worker.take(job);
            }
            for act in finish {
                act(&worker.handle);
            }
            let _ = end.send(());
        }));
        let code = bridge::launch(&options.to_string());
        // No more commands: the thread does what is left and then finishes.
        lock(&SHARED.jobs).take();
        if lock(&SHARED.begin).take().is_none() && ended.recv_timeout(Duration::from_secs(5)).is_err() {
            eprintln!("Rt: a command did not end in time");
        }
        ExitCode::from(code.clamp(0, 255) as u8)
    }
}

struct Worker {
    handle: Handle,
    commands: HashMap<String, Command>,
    watchers: HashMap<String, Watcher>,
    opened: Option<Act<Vec<String>>>,
    changed: Option<Act<PathBuf>>,
}

impl Worker {
    fn take(&mut self, job: Job) {
        match job {
            Job::Call { id, name, args } => {
                let said = match self.commands.get_mut(&name) {
                    Some(act) => catch_unwind(AssertUnwindSafe(|| act(&self.handle, args))).unwrap_or_else(|_| Err(Error("it stopped halfway".into()))),
                    None => Err(Error("there is no such command".into())),
                };
                match said {
                    Ok(v) => post("yes", &id.to_string(), &v),
                    Err(e) => {
                        eprintln!("Rt: {name}: {}", Wrapped(&e));
                        post("no", &id.to_string(), &json!(e.0));
                    }
                }
            }
            Job::Written { name, value } => {
                if let Some(act) = self.watchers.get_mut(&name) {
                    let _ = catch_unwind(AssertUnwindSafe(|| act(&self.handle, value)));
                }
            }
            Job::Opened(words) => {
                if let Some(act) = &mut self.opened {
                    let _ = catch_unwind(AssertUnwindSafe(|| act(&self.handle, words)));
                }
            }
            Job::Changed(path) => {
                if let Some(act) = &mut self.changed {
                    let _ = catch_unwind(AssertUnwindSafe(|| act(&self.handle, path)));
                }
            }
        }
    }
}

fn hand(job: Job) {
    if let Some(s) = &*lock(&SHARED.jobs) {
        let _ = s.send(job);
    }
}

/// Qt is there to listen.
pub(crate) fn ready() {
    if let Some(begin) = lock(&SHARED.begin).take() {
        std::thread::spawn(begin);
    }
}

pub(crate) fn called(id: u64, name: &str, args: &str) {
    hand(Job::Call { id, name: name.into(), args: serde_json::from_str(args).unwrap_or_default() });
}

pub(crate) fn written(name: &str, value: &str) {
    let value: Value = serde_json::from_str(value).unwrap_or_default();
    lock(&SHARED.state).insert(name.into(), value.clone());
    hand(Job::Written { name: name.into(), value });
}

pub(crate) fn changed(path: &str) {
    hand(Job::Changed(path.into()));
}
