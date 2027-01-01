//! Jobs that may take longer than a frame has room for.
//!
//! The threads that Bevy keeps for long work do them besides the frames. Those
//! threads may be busy, for example with a character that is being read. Then
//! `Work::finish` does the jobs that none of them began.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use bevy::tasks::{AsyncComputeTaskPool, ComputeTaskPool};

pub type Job<T> = Box<dyn FnOnce() -> T + Send>;

pub struct Work<T> {
    shared: Arc<Shared<T>>,
}

struct Shared<T> {
    state: Mutex<State<T>>,
    /// Told whenever a job is over.
    over: Condvar,
}

struct State<T> {
    waiting: Vec<Job<T>>,
    /// How many jobs are being done.
    begun: usize,
    done: Vec<T>,
}

/// Counts a job as over, also when it panics.
struct Begun<'a, T>(&'a Shared<T>);

impl<T> Drop for Begun<'_, T> {
    fn drop(&mut self) {
        self.0.lock().begun -= 1;
        self.0.over.notify_all();
    }
}

impl<T> Shared<T> {
    fn lock(&self) -> MutexGuard<'_, State<T>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Does jobs until none waits any more.
    fn work(&self) {
        loop {
            let job = {
                let mut state = self.lock();
                let Some(job) = state.waiting.pop() else {
                    return;
                };
                state.begun += 1;
                job
            };
            let _begun = Begun(self);
            let done = job();
            self.lock().done.push(done);
        }
    }
}

impl<T: Send + 'static> Work<T> {
    /// The work `jobs`, which nobody does before `start` or `finish`.
    pub fn new(jobs: Vec<Job<T>>) -> Self {
        Self {
            shared: Arc::new(Shared {
                state: Mutex::new(State {
                    waiting: jobs,
                    begun: 0,
                    done: Vec::new(),
                }),
                over: Condvar::new(),
            }),
        }
    }

    /// Has the work done besides the frames from now on.
    pub fn start(&self) {
        let Some(pool) = AsyncComputeTaskPool::try_get() else {
            return;
        };
        let jobs = self.shared.lock().waiting.len();
        for _ in 0..jobs.min(pool.thread_num()) {
            let shared = self.shared.clone();
            pool.spawn(async move { shared.work() }).detach();
        }
    }

    pub fn is_done(&self) -> bool {
        let state = self.shared.lock();
        state.waiting.is_empty() && state.begun == 0
    }

    /// Waits for the jobs that were begun, and does the others side by side.
    /// The answers come in no fixed order.
    pub fn finish(self) -> Vec<T> {
        let waiting = self.shared.lock().waiting.len();
        match ComputeTaskPool::try_get().filter(|_| waiting > 1) {
            Some(pool) => {
                pool.scope(|scope| {
                    for _ in 0..waiting {
                        scope.spawn(async { self.shared.work() });
                    }
                });
            }
            None => self.shared.work(),
        }
        let mut state = self.shared.lock();
        while state.begun > 0 {
            state = (self.shared.over.wait(state)).unwrap_or_else(PoisonError::into_inner);
        }
        std::mem::take(&mut state.done)
    }
}
