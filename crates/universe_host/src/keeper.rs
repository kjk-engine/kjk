//! Saves a universe into a database while the game goes on.
//!
//! The thread of the universe only copies it between two ticks (`Universe::checkpoint`). The
//! [`Keeper`] has a thread of its own, which writes the copy as one [`Commit`] for the
//! [`Database`]. While it writes, it takes no other copy.
//!
//! A universe is written soon after something that must not be lost, such as a trade or a
//! docking, and from time to time in any case ([`Pace`]). Each commit has everything that
//! changed since the last one in all cells, so nothing is in two places in the database.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::Instant;

use sim::handoff::HandoffMarks;
use sim::{Checkpoint, DeferredModEvent, UniverseHead, Written, topic_matches};

use crate::storage::{Claim, Commit, Database, DatabaseError, Players, Reason};

/// When a universe is written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pace {
    /// So many ticks are at least between two copies.
    pub least: u64,
    /// After so many ticks a universe is copied in any case.
    pub most: u64,
    /// The events after which it is copied soon. A name that ends with `*` stands for all that
    /// begin like it.
    pub after: Vec<String>,
}

impl Default for Pace {
    fn default() -> Self {
        let after = [
            "space.dock.granted",
            "space.undocked",
            "space.travel.ended",
            "space.jump.entered",
            "space.jump.exited",
            "trade.accepted",
            "barter.completed",
            "item.acquired",
            "item.removed",
            "quest.stage",
            "vehicle.created",
            "vehicle.destroyed",
        ];
        Self {
            least: 30,
            most: 30 * 125,
            after: after.map(str::to_string).to_vec(),
        }
    }
}

/// What became of a copy.
#[derive(Debug, Clone, PartialEq)]
pub enum Kept {
    /// The database has it.
    Written(Box<Entry>),
    /// The database does not have it. The next copy is written with everything in it.
    Failed { tick: u64, why: String },
    /// Another process has the universe now, so this one must stop it.
    Superseded,
}

/// A commit that is in the database.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub number: u64,
    /// The last tick that is in it.
    pub tick: u64,
    pub reasons: Vec<Reason>,
    /// What it remembers of its handoffs (`Handoffs::saved`).
    pub handoffs: HandoffMarks,
    pub rows: usize,
    pub bytes: usize,
    /// How long the thread worked on it.
    pub took_us: u64,
}

struct Job {
    copy: Box<Checkpoint>,
    players: Players,
    reasons: Vec<Reason>,
}

/// Writes one universe.
pub struct Keeper {
    pace: Pace,
    jobs: Option<Sender<Job>>,
    done: Receiver<Kept>,
    thread: Option<JoinHandle<()>>,
    /// What has happened since the last copy.
    reasons: Vec<Reason>,
    /// When the last copy was made. None before the first one.
    last: Option<u64>,
    is_busy: bool,
    is_over: bool,
}

impl Keeper {
    /// Starts the thread of `writer`.
    pub fn start(mut writer: Writer, pace: Pace) -> Self {
        let (jobs, work) = channel::<Job>();
        let (told, done) = channel::<Kept>();
        let thread = std::thread::Builder::new()
            .name(format!("kjk-keeper-{}", writer.universe))
            .spawn(move || {
                while let Ok(job) = work.recv() {
                    let kept = writer.write(*job.copy, job.players, job.reasons);
                    let is_over = kept == Kept::Superseded;
                    if told.send(kept).is_err() || is_over {
                        break;
                    }
                }
            })
            .expect("the thread that saves the universe did not start");
        Self {
            pace,
            jobs: Some(jobs),
            done,
            thread: Some(thread),
            reasons: Vec::new(),
            last: None,
            is_busy: false,
            is_over: false,
        }
    }

    /// The universe is written soon because of `reason`.
    pub fn note(&mut self, reason: Reason) {
        self.reasons.push(reason);
    }

    /// Notes those of the events of a tick after which the universe is written.
    pub fn hear(&mut self, events: &[DeferredModEvent]) {
        for event in events {
            let after = self.pace.after.iter();
            if !{ after }.any(|filter| topic_matches(filter, &event.topic)) {
                continue;
            }
            let who = event.actors.into_iter().flatten();
            self.reasons.push(Reason {
                tick: event.tick,
                what: event.topic.clone(),
                who: who.collect(),
                seat: None,
            });
        }
    }

    /// Whether the universe should be copied after `tick`.
    pub fn wants(&self, tick: u64) -> bool {
        if self.is_busy || self.is_over {
            return false;
        }
        let since = self.last.map_or(u64::MAX, |last| tick.saturating_sub(last));
        since >= self.pace.most || !self.reasons.is_empty() && since >= self.pace.least
    }

    /// Writes a copy with the players `players`. The caller hears later what became of it
    /// ([`Self::poll`]).
    pub fn keep(&mut self, copy: Checkpoint, players: Players) {
        self.last = Some(copy.tick());
        let job = Job {
            copy: Box::new(copy),
            players,
            reasons: std::mem::take(&mut self.reasons),
        };
        if let Some(jobs) = &self.jobs {
            self.is_busy = jobs.send(job).is_ok();
        }
    }

    /// What became of the last copy, once it is known.
    pub fn poll(&mut self) -> Option<Kept> {
        let kept = self.done.try_recv().ok()?;
        Some(self.took(kept))
    }

    /// Waits until the last copy is written.
    pub fn wait(&mut self) -> Option<Kept> {
        if !self.is_busy {
            return None;
        }
        let gone = || Kept::Failed {
            tick: self.last.unwrap_or(0),
            why: "the thread that saves the universe stopped".to_string(),
        };
        let kept = self.done.recv().unwrap_or_else(|_| gone());
        Some(self.took(kept))
    }

    fn took(&mut self, kept: Kept) -> Kept {
        self.is_busy = false;
        self.is_over |= kept == Kept::Superseded;
        if let Kept::Failed { tick, why } = &kept {
            // It is tried again as soon as the pace lets it.
            self.reasons.push(Reason {
                tick: *tick,
                ..Reason::of_server(format!("server.failed: {why}"))
            });
        }
        kept
    }
}

impl Drop for Keeper {
    /// A copy that the thread has is still written.
    fn drop(&mut self) {
        self.jobs.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The universe of a claim, and what the database has of it. There is none when nobody has
/// written one yet.
pub fn load(claim: &Claim) -> Result<Option<(UniverseHead, Written)>, sim::DecodeError> {
    match claim.rows.is_empty() {
        true => Ok(None),
        false => UniverseHead::from_rows(&claim.rows).map(Some),
    }
}

/// Turns copies of a universe into commits. A [`Keeper`] has one on its thread, and a program
/// that has no other work to do can use one directly.
pub struct Writer {
    database: Box<dyn Database>,
    universe: u16,
    term: u64,
    /// The number of the last commit in the database.
    number: u64,
    written: Written,
    /// The next commit is whole, because nobody knows what the database has.
    is_unsure: bool,
}

impl Writer {
    /// Goes on after `claim`. `written` is what [`load`] gave with the universe. A new universe
    /// has none, and the first commit replaces whatever the database has.
    pub fn new(
        database: Box<dyn Database>,
        universe: u16,
        claim: &Claim,
        written: Option<Written>,
    ) -> Self {
        Self {
            database,
            universe,
            term: claim.term,
            number: claim.number,
            is_unsure: written.is_none(),
            written: written.unwrap_or_else(Written::default),
        }
    }

    /// Writes a copy with the players `players` that was made because of `reasons`.
    pub fn write(&mut self, copy: Checkpoint, players: Players, reasons: Vec<Reason>) -> Kept {
        let began = Instant::now();
        let (tick, time_ms) = (copy.tick(), copy.time_ms());
        let head = copy.finish();
        let is_whole = self.is_unsure;
        let (changes, written) = match is_whole {
            true => head.changes(&Written::default()),
            false => head.changes(&self.written),
        };
        let commit = Commit {
            universe: self.universe,
            number: self.number + 1,
            term: self.term,
            tick,
            time_ms,
            reasons,
            guests: players.guests,
            gone: players.gone,
            is_whole,
            changes,
        };
        match self.database.commit(&commit) {
            Ok(()) => {
                self.number = commit.number;
                self.written = written;
                self.is_unsure = false;
                let values = commit
                    .changes
                    .iter()
                    .filter_map(|(_, value)| value.as_ref());
                Kept::Written(Box::new(Entry {
                    number: commit.number,
                    tick,
                    handoffs: head.handoffs().clone(),
                    rows: commit.changes.len(),
                    bytes: values.map(|value| value.len()).sum(),
                    reasons: commit.reasons,
                    took_us: began.elapsed().as_micros() as u64,
                }))
            }
            Err(DatabaseError::Superseded) => Kept::Superseded,
            Err(DatabaseError::Failed(why)) => {
                self.is_unsure = true;
                Kept::Failed { tick, why }
            }
        }
    }
}
