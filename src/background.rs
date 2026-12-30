//! Independent work. Only the workers call application code. The Qt thread
//! can submit or cancel without waiting for a free worker.
use crate::{
    Result,
    app::{Call, lock, post, reply, run_command},
};
use serde::Serialize;
use std::{
    collections::{HashMap, VecDeque},
    sync::{
        Arc, Condvar, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

/// One [`crate::App::background`] call, including its cancellation and progress.
#[derive(Default)]
pub struct Task {
    id: u64,
    cancelled: AtomicBool,
    sleep: Mutex<()>,
    wake: Condvar,
}

impl Task {
    /// A request number unique within this run of the app.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// Check between chunks of work. A cancelled task's reply is discarded.
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    /// Pause for at most `timeout`. Returns true if cancellation or shutdown
    /// interrupted the wait. Useful for retry delays without a polling loop.
    pub fn wait_cancelled(&self, timeout: Duration) -> bool {
        let (_guard, _) = self
            .wake
            .wait_timeout_while(lock(&self.sleep), timeout, |_| !self.is_cancelled())
            .unwrap_or_else(PoisonError::into_inner);
        self.is_cancelled()
    }

    /// Send a snapshot to QML's `Rt.progress(request, data)`. When Qt is
    /// busy, a newer snapshot replaces the pending one for this request.
    pub fn progress(&self, data: impl Serialize) {
        if self.id != 0 && !self.is_cancelled() {
            post("progress", &self.id.to_string(), data);
        }
    }

    fn cancel(&self) -> bool {
        // Pair with the waiter checking its predicate before sleeping.
        let _guard = lock(&self.sleep);
        let first = !self.cancelled.swap(true, Ordering::Relaxed);
        self.wake.notify_all();
        first
    }
}

pub(crate) type Action = Box<dyn Fn(&Task, &str) -> Result<String> + Send + Sync>;

#[derive(Default)]
struct Queue {
    waiting: VecDeque<Call>,
    running: HashMap<u64, Arc<Task>>,
    closed: bool,
}

pub(crate) struct Pool {
    pub actions: HashMap<String, Action>,
    workers: usize,
    capacity: usize,
    queue: Mutex<Queue>,
    ready: Condvar,
}

impl Default for Pool {
    fn default() -> Self {
        Self {
            actions: HashMap::new(),
            workers: 2,
            capacity: 32,
            queue: Mutex::default(),
            ready: Condvar::new(),
        }
    }
}

impl Pool {
    pub fn limits(&mut self, workers: usize, capacity: usize) {
        assert!(
            workers > 0 && capacity > 0,
            "background limits must both be positive"
        );
        self.workers = workers;
        self.capacity = capacity;
    }

    pub fn submit(&self, call: Call) -> bool {
        let mut q = lock(&self.queue);
        if q.closed || q.waiting.len() >= self.capacity {
            return false;
        }
        q.waiting.push_back(call);
        self.ready.notify_one();
        true
    }

    pub fn cancel(&self, id: u64) -> bool {
        let mut q = lock(&self.queue);
        if let Some(task) = q.running.get(&id) {
            return task.cancel();
        }
        if let Some(at) = q.waiting.iter().position(|c| c.id == id) {
            q.waiting.remove(at);
            return true;
        }
        false
    }

    pub fn close(&self) {
        let mut q = lock(&self.queue);
        q.closed = true;
        q.waiting.clear();
        for task in q.running.values() {
            task.cancel();
        }
        self.ready.notify_all();
    }

    pub fn run(&self, serial: impl FnOnce()) {
        thread::scope(|scope| {
            for i in 0..self.workers {
                // A slow start hook can outlive the window.
                if lock(&self.queue).closed {
                    break;
                }
                let worker = thread::Builder::new().name(format!("rt-background-{i}"));
                if let Err(e) = worker.spawn_scoped(scope, || self.work()) {
                    eprintln!(
                        "Rt: started {i} of {} background workers: {e}",
                        self.workers
                    );
                    if i == 0 {
                        let mut q = lock(&self.queue);
                        q.closed = true;
                        let waiting = std::mem::take(&mut q.waiting);
                        drop(q);
                        for call in waiting {
                            reply(&call, Err("no background workers available".into()));
                        }
                    }
                    break;
                }
            }
            serial();
        });
    }

    fn work(&self) {
        loop {
            let mut q = lock(&self.queue);
            while q.waiting.is_empty() && !q.closed {
                q = self.ready.wait(q).unwrap_or_else(PoisonError::into_inner);
            }
            let Some(call) = q.waiting.pop_front() else {
                return;
            };
            let task = Arc::new(Task {
                id: call.id,
                ..Task::default()
            });
            q.running.insert(call.id, task.clone());
            drop(q);

            let result = run_command(|| self.actions[&call.name](&task, &call.args));
            lock(&self.queue).running.remove(&call.id);
            if !task.is_cancelled() {
                reply(&call, result);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn call(id: u64) -> Call {
        Call {
            id,
            name: "work".into(),
            args: id.to_string(),
        }
    }

    #[test]
    fn a_wait_can_time_out_or_be_cancelled_before_it_starts() {
        let task = Task::default();
        assert!(!task.wait_cancelled(Duration::ZERO));
        assert!(task.cancel());
        assert!(!task.cancel());
        assert!(task.wait_cancelled(Duration::from_secs(5)));
    }

    #[test]
    fn custom_limits_bound_running_and_waiting_work_separately() {
        let mut pool = Pool::default();
        pool.limits(1, 1);
        let (tx, rx) = mpsc::channel();
        pool.actions.insert(
            "work".into(),
            Box::new(move |task, _| {
                tx.send(task.id())?;
                task.wait_cancelled(Duration::from_secs(5));
                Ok("null".into())
            }),
        );
        assert!(pool.submit(call(1)));
        pool.run(|| {
            let first = rx.recv_timeout(Duration::from_secs(2));
            let queued = pool.submit(call(2));
            let full = !pool.submit(call(3));
            pool.cancel(1);
            let second = rx.recv_timeout(Duration::from_secs(2));
            pool.close();
            assert_eq!((first, queued, full, second), (Ok(1), true, true, Ok(2)));
        });
    }

    #[test]
    #[should_panic(expected = "positive")]
    fn a_zero_capacity_cannot_strand_tasks() {
        Pool::default().limits(2, 0);
    }

    #[test]
    fn cancel_queued_work_frees_capacity() {
        let pool = Pool::default();
        for id in 0..32 {
            assert!(pool.submit(call(id)));
        }
        assert!(!pool.submit(call(32)));
        assert!(pool.cancel(8));
        assert!(!pool.cancel(8));
        assert!(pool.submit(call(32)));
        pool.close();
        assert!(!pool.submit(call(33)));
        assert!(lock(&pool.queue).waiting.is_empty());
    }

    #[test]
    fn independent_calls_cancel_and_join_on_shutdown() {
        let mut pool = Pool::default();
        let (tx, rx) = mpsc::channel();
        let timeout = Duration::from_secs(5);
        pool.actions.insert(
            "work".into(),
            Box::new(move |task, id| {
                tx.send(id.to_owned()).unwrap();
                assert_eq!(task.id().to_string(), id);
                tx.send(format!("{} {}", id, task.wait_cancelled(timeout)))
                    .unwrap();
                Ok("null".into())
            }),
        );
        for id in 0..4 {
            assert!(pool.submit(call(id)));
        }
        let mut seen = vec![];
        pool.run(|| {
            // Close the queue even on timeout so a regression can't deadlock the test.
            for _ in 0..2 {
                if let Ok(id) = rx.recv_timeout(timeout) {
                    seen.push(id);
                }
            }
            pool.cancel(2);
            pool.cancel(0);
            for _ in 0..2 {
                if let Ok(id) = rx.recv_timeout(timeout) {
                    seen.push(id);
                }
            }
            pool.close();
        });
        seen.extend(rx.try_iter());
        seen[..2].sort();
        seen[4..].sort();
        assert_eq!(
            seen,
            ["0", "1", "0 true", "3", "1 true", "3 true"].map(String::from)
        );
    }
}
