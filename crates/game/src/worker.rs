//! One thread for jobs of one kind, which run on it one after another.

use std::sync::OnceLock;
use std::sync::mpsc::{Sender, channel};

type Job = Box<dyn FnOnce() + Send>;

/// A thread that starts with the first job it is given. A program keeps one
/// in a `static` for each kind of job, so that many jobs at once do not take
/// the processor from the threads that compile shaders. Those jobs also stay
/// off the async compute threads, which a first start keeps busy with shaders
/// for many seconds.
pub struct Worker {
    name: &'static str,
    jobs: OnceLock<Option<Sender<Job>>>,
}

impl Worker {
    pub const fn new(name: &'static str) -> Worker {
        Worker {
            name,
            jobs: OnceLock::new(),
        }
    }

    /// Runs `job` after the jobs given before it. A job that panics on the
    /// thread is logged, and the next one runs. Without a thread `job` runs
    /// at once, before this returns.
    pub fn run(&self, job: impl FnOnce() + Send + 'static) {
        let jobs = self.jobs.get_or_init(|| {
            let (send, jobs) = channel::<Job>();
            let name = self.name;
            std::thread::Builder::new()
                .name(self.name.into())
                .spawn(move || {
                    for job in jobs {
                        if let Err(error) = crate::crash::catch_panic(job) {
                            bevy::log::error!("a job for {name} panicked: {error}");
                        }
                    }
                })
                .inspect_err(|error| bevy::log::warn!("no thread for {}: {error}", self.name))
                .is_ok()
                .then_some(send)
        });
        let job: Job = Box::new(job);
        match jobs {
            Some(jobs) => {
                if let Err(refused) = jobs.send(job) {
                    refused.0();
                }
            }
            None => job(),
        }
    }
}
