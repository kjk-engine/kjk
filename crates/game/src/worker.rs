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

/// `kjk sim probes --only "worker thread"`, and the approved test
/// `worker_after_panic`.
#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    vec![(
        "a job runs on the thread of the job that panicked before it",
        panic_probe(),
    )]
}

#[cfg(feature = "probes")]
fn panic_probe() -> Result<String, String> {
    const PATIENCE: std::time::Duration = std::time::Duration::from_secs(60);
    let worker = Worker::new("worker probe");
    let (send, threads) = channel();
    let first = send.clone();
    worker.run(move || {
        let _ = first.send(std::thread::current().id());
        panic!("the panic that the worker probe makes on purpose");
    });
    let panicked = threads
        .recv_timeout(PATIENCE)
        .map_err(|error| format!("the first job did not run: {error}"))?;
    worker.run(move || {
        let _ = send.send(std::thread::current().id());
    });
    let next = threads
        .recv_timeout(PATIENCE)
        .map_err(|error| format!("the job after the panic did not run: {error}"))?;
    if next != panicked || next == std::thread::current().id() {
        return Err(format!(
            "the job that panicked ran on {panicked:?}, and the next one on {next:?}"
        ));
    }
    Ok("the second job ran on the worker's own thread".into())
}
