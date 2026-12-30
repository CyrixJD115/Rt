use crate::{
    background::{Pool, Task},
    bridge, single,
};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};
use std::{
    collections::HashMap,
    fmt::{self, Display},
    panic::{AssertUnwindSafe, catch_unwind},
    path::PathBuf,
    process::ExitCode,
    sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError, mpsc},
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

type Command = Box<dyn FnMut(&Handle, &str) -> Result<String> + Send>;
type Watcher = Box<dyn FnMut(&Handle, &Value) + Send>;
type Act<T> = Box<dyn FnMut(&Handle, T) + Send>;
type Once = Box<dyn FnOnce(&Handle) + Send>;

pub(crate) struct Call {
    pub id: u64,
    pub name: String,
    pub args: String,
}

enum Job {
    Call(Call),
    Written { name: String, value: Arc<Value> },
    Opened(Vec<String>),
    Changed(PathBuf),
}

struct Inbox {
    serial: mpsc::Sender<Job>,
    pool: Option<Arc<Pool>>,
}

#[derive(Default)]
struct State {
    values: HashMap<String, Arc<Value>>,
    // A queued Rust write must not undo a QML edit made after it.
    edits: u64,
}

impl State {
    fn replace(&mut self, name: &str, value: Value) -> Option<Arc<Value>> {
        if self.values.get(name).map(Arc::as_ref) == Some(&value) {
            return None;
        }
        let value = Arc::new(value);
        self.values.insert(name.into(), value.clone());
        Some(value)
    }
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    jobs: Mutex<Option<Inbox>>,
    begin: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// Serializes outgoing messages, including state commits. Qt writes only
    /// take the state lock and never wait for outgoing JSON encoding.
    early: Mutex<Option<Vec<[String; 3]>>>,
}
static SHARED: LazyLock<Shared> = LazyLock::new(|| Shared { early: Mutex::new(Some(vec![])), ..Default::default() });

/// What one thread left behind when it panicked is still plain data.
pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn send(early: &mut Option<Vec<[String; 3]>>, what: &str, name: &str, json: String, edits: u64) {
    match early {
        Some(all) => all.push([what.into(), name.into(), json]),
        None => bridge::post(what, name, &json, edits),
    }
}

pub(crate) fn post(what: &str, name: &str, value: impl Serialize) {
    let json = serde_json::to_string(&value).unwrap_or_else(|e| panic!("Rt can only show what fits JSON: {e}"));
    post_json(what, name, json);
}

pub(crate) fn post_json(what: &str, name: &str, json: String) {
    send(&mut lock(&SHARED.early), what, name, json, 0);
}

fn plain(v: impl Serialize) -> Value {
    serde_json::to_value(v).unwrap_or_else(|e| panic!("Rt can only show what fits JSON: {e}"))
}

/// The window, from anywhere: clone it into threads and keep it.
#[derive(Clone)]
pub struct Handle(());

/// State changes collected by [`Handle::batch`].
pub struct Batch(Map<String, Value>);

impl Batch {
    /// Set a field. A repeated name keeps its position and takes its last value.
    pub fn set(&mut self, name: &str, value: impl Serialize) {
        self.0.insert(name.into(), plain(value));
    }
}

impl Handle {
    /// `Rt.state.<name>` in QML. What is bound to it changes at once.
    pub fn set(&self, name: &str, value: impl Serialize) {
        let value = plain(value);
        let mut early = lock(&SHARED.early);
        let mut state = lock(&SHARED.state);
        let Some(value) = state.replace(name, value) else { return };
        let edits = state.edits;
        drop(state);
        send(&mut early, "state", name, value.to_string(), edits);
    }

    /// Collect changes without holding locks. On return Rust commits them
    /// together. QML sees the changed fields in order, in one queued delivery.
    /// A binding can run between fields, just as with individual setters.
    pub fn batch(&self, change: impl FnOnce(&mut Batch)) {
        let mut batch = Batch(Map::new());
        change(&mut batch);
        let mut early = lock(&SHARED.early);
        let mut state = lock(&SHARED.state);
        let mut changed = Vec::with_capacity(batch.0.len());
        for (name, value) in batch.0 {
            if let Some(value) = state.replace(&name, value) {
                changed.push((name, value));
            }
        }
        let edits = state.edits;
        drop(state);
        if !changed.is_empty() {
            // Pairs preserve insertion order even when Qt sorts object keys.
            let pairs: Vec<_> = changed.iter().map(|(name, v)| (name, v.as_ref())).collect();
            send(&mut early, "batch", "", serde_json::to_string(&pairs).expect("JSON values"), edits);
        }
    }

    pub fn get<T: DeserializeOwned>(&self, name: &str) -> Result<T> {
        let value = lock(&SHARED.state).values.get(name).cloned();
        T::deserialize(value.as_deref().unwrap_or(&Value::Null)).map_err(|e| Error(format!("{name}: {e}")))
    }

    /// `Rt.lists.<name>` is a model for views and repeaters. Use unique keys
    /// so local edits and moves preserve delegates. Qt Quick may recreate
    /// delegates during large, fragmented reorders. For sparse updates
    /// to an existing keyed list, use [`Self::edit_list`].
    pub fn list(&self, name: &str, key: &str, rows: impl Serialize) {
        post("list", name, (key, rows));
    }

    /// Arrives as the signal `said(name, data)` of `Rt`.
    pub fn emit(&self, name: &str, data: impl Serialize) {
        post("event", name, data);
    }

    /// These files and folders from now on, instead of those before. `changed`
    /// hears of each one that is written, replaced, made or removed.
    pub fn follow<P: Into<PathBuf>>(&self, paths: impl IntoIterator<Item = P>) {
        let all: Vec<PathBuf> = paths.into_iter().map(Into::into).collect();
        post("follow", "", all);
    }

    pub fn quit(&self, code: u8) {
        post("quit", "", code);
    }
}

/// See `qml!`.
pub struct Qml {
    #[doc(hidden)]
    pub load: fn(),
    #[doc(hidden)]
    pub folder: &'static str,
}

/// One application per process. Configure it on the main thread, then
/// call [`Self::run`]. A QML application can create multiple windows.
pub struct App {
    id: String,
    title: String,
    icon: String,
    handle: Handle,
    commands: HashMap<String, Command>,
    pool: Pool,
    watchers: HashMap<String, Watcher>,
    start: Vec<Once>,
    finish: Vec<Once>,
    opened: Option<Act<Vec<String>>>,
    changed: Option<Act<PathBuf>>,
}

impl App {
    /// `id` is the name of the desktop file, such as `org.example.Notes`.
    pub fn new(id: &str, title: &str) -> Self {
        Self {
            id: id.into(), title: title.into(), icon: String::new(), handle: Handle(()),
            commands: HashMap::new(), pool: Pool::default(), watchers: HashMap::new(),
            start: vec![], finish: vec![], opened: None, changed: None,
        }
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
    /// window never waits. For independent work see [`Self::background`].
    pub fn on<A: DeserializeOwned, R: Serialize>(mut self, name: &str, mut act: impl FnMut(&Handle, A) -> Result<R> + Send + 'static) -> Self {
        self.check_name(name);
        self.commands.insert(name.into(), Box::new(move |rt, args| {
            let result = act(rt, arguments(args)?)?;
            Ok(serde_json::to_string(&result)?)
        }));
        self
    }

    /// An independent, cancellable `Rt.call` or `Rt.latest`. Results may
    /// arrive in any order. Return the result to QML and keep ordered
    /// mutations in [`Self::on`]. See [`Self::background_limits`].
    pub fn background<A: DeserializeOwned, R: Serialize>(mut self, name: &str, act: impl Fn(&Task, A) -> Result<R> + Send + Sync + 'static) -> Self {
        self.check_name(name);
        self.pool.actions.insert(name.into(), Box::new(move |task, args| {
            let result = act(task, arguments(args)?)?;
            Ok(serde_json::to_string(&result)?)
        }));
        self
    }

    /// Set the shared number of background workers and waiting calls.
    /// Defaults to 2 workers and 32 queue slots. A full queue rejects new
    /// requests immediately. No workers start without a background handler.
    ///
    /// # Panics
    /// Panics if either limit is zero.
    pub fn background_limits(mut self, workers: usize, queued: usize) -> Self {
        self.pool.limits(workers, queued);
        self
    }

    fn check_name(&self, name: &str) {
        assert!(!self.commands.contains_key(name) && !self.pool.actions.contains_key(name), "there are two commands '{name}'");
    }

    /// When QML writes `Rt.state.<name>`. Not for what Rust sets itself.
    pub fn watch<T: DeserializeOwned>(mut self, name: &str, mut act: impl FnMut(&Handle, T) + Send + 'static) -> Self {
        let own = name.to_owned();
        let act: Watcher = Box::new(move |rt, value| match T::deserialize(value) {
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

    /// Runs when the window has closed and ordered commands have drained.
    /// Background tasks have been asked to stop and may still be winding down.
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

    /// Shows `Main.qml` and stays until it is closed. Call once on the main
    /// thread. A second call, including one during shutdown, returns failure.
    ///
    /// Built for debugging it reads the folder itself and shows every change
    /// when it is saved. `RT_SHOT=file.png`, `RT_SCRIPT` and `RT_WAIT` are for
    /// tests: lines of script in the window, a picture, and the end.
    /// A debug test can set `RT_TEST_ROOT` to a private copy containing `qml/`.
    pub fn run(self, qml: Qml) -> ExitCode {
        // The Qt application, singleton registration and Rust inbox are
        // process-wide. Even a finished run can still have live handles.
        static LAUNCHED: std::sync::OnceLock<()> = std::sync::OnceLock::new();
        if LAUNCHED.set(()).is_err() {
            eprintln!("Rt: App::run can only be called once per process");
            return ExitCode::FAILURE;
        }
        let var = |k: &str| std::env::var(k).unwrap_or_default();
        let words: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
        // A test never joins the window somebody is working in.
        let test = !var("RT_SHOT").is_empty() || !var("RT_SCRIPT").is_empty();
        let listener = if self.opened.is_some() && !test {
            match single::claim(&self.id, &words) {
                single::Place::Handed => return ExitCode::SUCCESS,
                single::Place::Unconfirmed => return ExitCode::FAILURE,
                single::Place::First(at) => at,
            }
        } else { None };
        (qml.load)();
        let mut folder = PathBuf::new();
        if cfg!(debug_assertions) {
            if let Some(root) = std::env::var_os("RT_TEST_ROOT").filter(|s| test && !s.is_empty()) {
                let path = PathBuf::from(root).join("qml");
                let Ok(dir) = std::path::absolute(&path) else { return ExitCode::FAILURE };
                if !dir.join("Main.qml").is_file() {
                    eprintln!("Rt: no Main.qml in {}", dir.display());
                    return ExitCode::FAILURE;
                }
                folder = dir;
            } else if std::path::Path::new(qml.folder).join("Main.qml").is_file() {
                folder = qml.folder.into();
            }
        }
        let (send, jobs) = mpsc::channel();
        let pool = (!self.pool.actions.is_empty()).then(|| Arc::new(self.pool));
        *lock(&SHARED.jobs) = Some(Inbox { serial: send, pool: pool.clone() });
        let options = {
            // Keep buffering until Qt has actually opened its event queue.
            let first = lock(&SHARED.early).replace(Vec::new()).unwrap_or_default();
            json!({ "id": self.id, "title": self.title, "icon": self.icon, "folder": folder, "first": first,
                "script": var("RT_SCRIPT"), "shot": var("RT_SHOT"), "wait": var("RT_WAIT").parse().unwrap_or(1500), "step": var("RT_STEP").parse().unwrap_or(400) })
        };
        let mut worker = Worker { handle: self.handle, commands: self.commands, watchers: self.watchers, opened: self.opened, changed: self.changed };
        let (start, finish) = (self.start, self.finish);
        let (end, ended) = mpsc::channel();
        *lock(&SHARED.begin) = Some(Box::new(move || {
            let server = listener.and_then(|at| {
                single::listen(at, |words, token| {
                    if !hand(Job::Opened(words)) {
                        return false;
                    }
                    post("raise", "", token);
                    true
                }).inspect_err(|e| eprintln!("Rt: cannot listen for another start: {e}")).ok()
            });
            hooks(&worker.handle, start);
            worker.take(Job::Opened(words));
            let serial = move || {
                for job in jobs {
                    worker.take(job);
                }
                hooks(&worker.handle, finish);
                // Keep the single-instance lock through the final save.
                drop(server);
            };
            match pool {
                Some(pool) => pool.run(serial),
                None => serial(),
            }
            let _ = end.send(());
        }));
        let code = bridge::launch(&options.to_string());
        // No more commands: the thread does what is left and then finishes.
        if let Some(inbox) = lock(&SHARED.jobs).take() {
            if let Some(pool) = inbox.pool {
                pool.close();
            }
            drop(inbox.serial);
        }
        if lock(&SHARED.begin).take().is_none() && matches!(ended.recv_timeout(Duration::from_secs(5)), Err(mpsc::RecvTimeoutError::Timeout)) {
            eprintln!("Rt: a command did not end in time");
        }
        ExitCode::from(code.clamp(0, 255) as u8)
    }
}

fn arguments<A: DeserializeOwned>(args: &str) -> Result<A> {
    serde_json::from_str(args).map_err(|e| Error(format!("wrong arguments: {e}")))
}

pub(crate) fn run_command(act: impl FnOnce() -> Result<String>) -> Result<String> {
    catch_unwind(AssertUnwindSafe(act)).unwrap_or_else(|_| Err(Error("it stopped halfway".into())))
}

pub(crate) fn reply(call: &Call, result: Result<String>) {
    let id = call.id.to_string();
    match result {
        Ok(json) => send(&mut lock(&SHARED.early), "yes", &id, json, 0),
        Err(e) => {
            eprintln!("Rt: {}: {}", call.name, Wrapped(&e));
            post("no", &id, e.0);
        }
    }
}

fn hooks(handle: &Handle, actions: Vec<Once>) {
    for act in actions {
        // A failed start must not strand promises, and a failed finish
        // must not prevent later cleanup actions from running.
        let _ = catch_unwind(AssertUnwindSafe(|| act(handle)));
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
            Job::Call(call) => {
                let said = match self.commands.get_mut(&call.name) {
                    Some(act) => run_command(|| act(&self.handle, &call.args)),
                    None => Err(Error("there is no such command".into())),
                };
                reply(&call, said);
            }
            Job::Written { name, value } => {
                if let Some(act) = self.watchers.get_mut(&name) {
                    let _ = catch_unwind(AssertUnwindSafe(|| act(&self.handle, &value)));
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

fn hand(job: Job) -> bool {
    lock(&SHARED.jobs).as_ref().is_some_and(|s| s.serial.send(job).is_ok())
}

/// Qt is there to listen.
pub(crate) fn ready() -> bool {
    {
        let mut early = lock(&SHARED.early);
        for [what, name, json] in early.take().unwrap_or_default() {
            bridge::post(&what, &name, &json, 0);
        }
    }
    let Some(begin) = lock(&SHARED.begin).take() else { return false };
    if let Err(e) = std::thread::Builder::new().name("rt-commands".into()).spawn(begin) {
        eprintln!("Rt: cannot start command worker: {e}");
        return false;
    }
    true
}

pub(crate) fn called(id: u64, name: &str, args: &str) -> bool {
    let call = Call { id, name: name.into(), args: args.into() };
    let jobs = lock(&SHARED.jobs);
    let Some(inbox) = jobs.as_ref() else { return false };
    if let Some(pool) = &inbox.pool && pool.actions.contains_key(name) {
        return pool.submit(call);
    }
    inbox.serial.send(Job::Call(call)).is_ok()
}

pub(crate) fn is_background(name: &str) -> bool {
    let jobs = lock(&SHARED.jobs);
    jobs.as_ref().and_then(|inbox| inbox.pool.as_ref()).is_some_and(|pool| pool.actions.contains_key(name))
}

pub(crate) fn cancel(id: u64) -> bool {
    let jobs = lock(&SHARED.jobs);
    jobs.as_ref().and_then(|inbox| inbox.pool.as_ref()).is_some_and(|pool| pool.cancel(id))
}

pub(crate) fn written(name: &str, value: &str) -> u64 {
    // Revision zero is reserved for a rejected write.
    let Ok(value) = serde_json::from_str::<Value>(value) else { return 0 };
    let value = Arc::new(value);
    let mut state = lock(&SHARED.state);
    state.edits += 1;
    let edits = state.edits;
    state.values.insert(name.into(), value.clone());
    drop(state);
    hand(Job::Written { name: name.into(), value });
    edits
}

/// Only used to roll back a failed QML edit. An absent field has no JSON.
pub(crate) fn current(name: &str) -> String {
    let value = lock(&SHARED.state).values.get(name).cloned();
    value.map(|v| v.to_string()).unwrap_or_default()
}

pub(crate) fn changed(path: &str) {
    hand(Job::Changed(path.into()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_json_does_not_overwrite_state() {
        assert_eq!(current("input"), "");
        assert_ne!(written("input", "42"), 0);
        assert_eq!(written("input", "["), 0);
        assert_eq!(current("input"), "42");
    }

    #[test]
    fn a_panic_does_not_skip_later_hooks_or_commands() {
        let handle = Handle(());
        let (tx, rx) = mpsc::channel();
        hooks(&handle, vec![Box::new(|_| panic!("first")), Box::new(move |_| tx.send(()).unwrap())]);
        assert!(rx.try_recv().is_ok());
        assert!(run_command(|| panic!("bad call")).is_err());
        assert_eq!(run_command(|| Ok("true".into())).unwrap(), "true");
        assert!(arguments::<Option<String>>("[").is_err());
    }

    #[test]
    fn batch_keeps_first_position_and_final_value() {
        let handle = Handle(());
        handle.set("same", 1);
        handle.batch(|batch| {
            batch.set("z", 2);
            batch.set("a", "hello");
            batch.set("same", 1);
            batch.set("z", 3);
            assert_eq!(handle.get::<Value>("z").unwrap(), Value::Null);
        });
        handle.batch(|batch| batch.set("z", 3));
        assert_eq!(handle.get::<i32>("z").unwrap(), 3);
        let early = lock(&SHARED.early);
        let messages = early.as_ref().unwrap();
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[1][0], "batch");
        assert_eq!(messages[1][2], r#"[["z",3],["a","hello"]]"#);
    }

    #[test]
    #[should_panic(expected = "two commands")]
    fn command_names_are_unique_across_workers() {
        App::new("org.example.Test", "Test")
            .background("do", |_, (): ()| Ok(()))
            .on("do", |_, (): ()| Ok(()));
    }
}
