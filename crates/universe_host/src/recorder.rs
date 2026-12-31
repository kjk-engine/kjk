//! Keeps recordings of a universe while the game goes on, so that a fault can be looked into
//! later.
//!
//! The universe is recorded in parts, and each part is a file that replays without the ones
//! before it ([`UniverseRecording`]). The thread of the universe only copies it at the
//! beginning of a part. The [`Recorder`] has a thread of its own, which does everything else.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;

use net::NetTime;
use net::session::server::Server;
use sim::{Checkpoint, Universe, UniverseRecording};

use crate::host::{Landed, UniverseHost};

/// The end of the names of the files.
const ENDS: &str = "kjkr";

enum Job {
    Begin(Box<Checkpoint>),
    Tick(Box<Landed>),
}

/// Writes the recordings of one universe into a folder.
pub struct Recorder {
    jobs: Option<Sender<Job>>,
    troubles: Receiver<String>,
    thread: Option<JoinHandle<()>>,
    /// A part has so many ticks.
    most: u64,
    /// The first tick that is not in the part any more. None before the first part.
    ends: Option<u64>,
}

impl Recorder {
    /// Records into `folder`, which is for this universe alone. A part has `ticks` ticks. When
    /// there are more than `keeps` files, the oldest one is deleted.
    pub fn start(folder: PathBuf, ticks: u64, keeps: usize) -> std::io::Result<Self> {
        std::fs::create_dir_all(&folder)?;
        let (jobs, work) = channel();
        let (tell, troubles) = channel();
        let thread = std::thread::Builder::new()
            .name("kjk-recorder".to_string())
            .spawn(move || {
                let mut part = None;
                let write = |part: Option<UniverseRecording>| {
                    let Some(part) = part.filter(|part| !part.ticks.is_empty()) else {
                        return;
                    };
                    if let Err(why) = keep(&folder, &part, keeps) {
                        // Nobody hears it when the host has stopped.
                        let _ = tell.send(format!("{}: {why}", folder.display()));
                    }
                };
                while let Ok(job) = work.recv() {
                    match job {
                        Job::Begin(copy) => {
                            let next = UniverseRecording::from_head(copy.finish());
                            write(part.replace(next));
                        }
                        Job::Tick(tick) => {
                            if let Some(part) = &mut part {
                                let (step, lifecycle) = (tick.stepped.step, tick.stepped.lifecycle);
                                part.push_tick(tick.tick, tick.msec, tick.input, lifecycle, &step);
                            }
                        }
                    }
                }
                write(part);
            })?;
        Ok(Self {
            jobs: Some(jobs),
            troubles,
            thread: Some(thread),
            most: ticks.max(1),
            ends: None,
        })
    }

    /// Whether the next part begins after `tick`, so that the recorder needs a copy of the
    /// universe.
    pub fn wants(&self, tick: u64) -> bool {
        self.ends.is_none_or(|ends| tick + 1 >= ends)
    }

    /// Begins a part with `copy`. The ticks before it were given to [`Self::note`] already.
    pub fn begin(&mut self, copy: Checkpoint) {
        self.ends = Some(copy.tick() + 1 + self.most);
        self.send(Job::Begin(Box::new(copy)));
    }

    /// The next part begins as soon as possible, because somebody took the universe out of its
    /// thread ([`crate::UniverseHost::with_universe`]).
    pub fn begin_again(&mut self) {
        self.ends = None;
    }

    /// The next ticks of the universe, in their order.
    pub fn note(&mut self, landed: Vec<Landed>) {
        for tick in landed {
            self.send(Job::Tick(Box::new(tick)));
        }
    }

    /// Takes the ticks that `host` has finished, and a copy of its universe when the next part
    /// begins.
    pub fn follow(
        &mut self,
        landed: Vec<Landed>,
        now: NetTime,
        (host, server): (&mut UniverseHost, &mut Server),
    ) {
        let tick = landed.last().map_or(host.tick(), |last| last.tick);
        self.note(landed);
        if self.wants(tick) {
            let (copy, landed) = host.with_universe(now, server, Universe::checkpoint);
            self.note(landed);
            if let Some(copy) = copy {
                self.begin(copy);
            }
        }
    }

    fn send(&self, job: Job) {
        if let Some(jobs) = &self.jobs {
            // The thread ends only when it panics, and then there is no recording.
            let _ = jobs.send(job);
        }
    }

    /// The next recording that could not be written, with the reason.
    pub fn poll_trouble(&mut self) -> Option<String> {
        self.troubles.try_recv().ok()
    }
}

/// The last part is written.
impl Drop for Recorder {
    fn drop(&mut self) {
        self.jobs = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The recordings in `folder`, the oldest one first. Other files are not among them.
pub fn recordings(folder: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut all: Vec<(u64, PathBuf)> = Vec::new();
    for entry in std::fs::read_dir(folder)? {
        let path = entry?.path();
        let is_ours = path.extension().is_some_and(|ends| ends == ENDS);
        let stem = path.file_stem().and_then(|stem| stem.to_str());
        let first = stem.and_then(|stem| stem.parse().ok());
        if let Some(first) = first.filter(|_| is_ours) {
            all.push((first, path));
        }
    }
    all.sort();
    Ok(all.into_iter().map(|(_, path)| path).collect())
}

/// Writes `part` and deletes the oldest recordings.
fn keep(folder: &Path, part: &UniverseRecording, keeps: usize) -> std::io::Result<()> {
    let name = format!("{:012}.{ENDS}", part.ticks[0].tick);
    // Nobody reads a file that is not whole.
    let unfinished = folder.join(format!("{name}.new"));
    std::fs::write(&unfinished, part.encode())?;
    std::fs::rename(&unfinished, folder.join(name))?;
    let all = recordings(folder)?;
    for old in &all[..all.len().saturating_sub(keeps.max(1))] {
        std::fs::remove_file(old)?;
    }
    Ok(())
}
