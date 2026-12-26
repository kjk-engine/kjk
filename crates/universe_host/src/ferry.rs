//! The thread that keeps the ships on their way on the disk ([`Handoffs`]).
//!
//! A write can take many milliseconds, so the universe does not wait for it. The host changes
//! the universe first and then gives the change to the [`Ferry`]. Until the ferry says that it
//! is on the disk, the host makes no copy of the universe for the database and lets nothing
//! else leave or come (`UniverseHost::sail_with`).
//!
//! The ferry also looks regularly for ships that come to its universe, and for the answers to
//! those that left it. The other universe can be in another process that uses the same folder.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::JoinHandle;
use std::time::Duration;

use sim::Universe;
use sim::handoff::{Arrival, Handoff, HandoffId, HandoffMarks};

use crate::handoff::{Crew, Failed, Handoffs, Store};

/// How often the ferry looks for ships and answers.
const LOOKS_EVERY: Duration = Duration::from_millis(50);
/// How long the ferry waits before it writes again what it could not write.
const TRIES_EVERY: Duration = Duration::from_millis(200);

/// What the host gives to the ferry.
enum Job {
    /// The ship left the universe.
    Ship(Box<Handoff>, Crew),
    /// The universe took the ship in.
    Taken(HandoffId, Box<Arrival>),
    /// The universe turned the ship down.
    Declined(HandoffId),
    /// The ship is back in the universe that it had left.
    Back(HandoffId, Box<Arrival>),
    /// A save of the universe is in the database.
    Saved(Box<HandoffMarks>),
}

/// What the ferry tells the host.
#[derive(Debug)]
pub enum News {
    /// The change that the host gave to the ferry is on the disk.
    Settled(HandoffId),
    /// The ship could not be written. It has to come back into the universe.
    NotStored(Box<Handoff>, String),
    /// A ship wants to come into the universe.
    Comes(Box<Handoff>, Crew),
    /// The other universe took the ship. Its players belong there now.
    Taken(HandoffId, Crew),
    /// The other universe turned the ship down.
    Declined(Box<Handoff>),
    /// The disk does not work. The ferry tries again.
    Trouble(String),
}

/// The thread with the disk.
pub struct Ferry {
    jobs: Option<Sender<Job>>,
    news: Receiver<News>,
    thread: Option<JoinHandle<()>>,
    stops: Arc<AtomicBool>,
}

impl Ferry {
    /// Starts the thread for `universe`. If the universe was loaded, [`Handoffs::recover`] has
    /// to be called before.
    pub fn start<S: Store + Send + 'static>(
        handoffs: Handoffs<S>,
        universe: &Universe,
    ) -> Result<Self, Failed> {
        let own = universe.share().nth;
        let mut sent = BTreeMap::new();
        for id in handoffs.all()? {
            if id.from != own || universe.is_done(id) {
                continue;
            }
            // Who came back with a later handoff is not sent away because of an old one.
            let (handoff, crew) = handoffs.read_with_crew(id)?;
            let mut everybody = handoff.everybody.iter();
            if !everybody.any(|one| universe.entity_cell(*one).is_some()) {
                sent.insert(id, crew);
            }
        }
        let (jobs, work) = channel();
        let (told, news) = channel();
        let stops = Arc::new(AtomicBool::new(false));
        let watch = Watch {
            handoffs,
            own,
            marks: universe.handoffs().clone(),
            offered: BTreeSet::new(),
            sent,
            trouble: None,
            told,
            stops: Arc::clone(&stops),
        };
        let thread = std::thread::Builder::new()
            .name(format!("kjk-ferry-{own}"))
            .spawn(move || watch.run(&work))
            .expect("the thread for the ships on their way did not start");
        Ok(Self {
            jobs: Some(jobs),
            news,
            thread: Some(thread),
            stops,
        })
    }

    fn give(&self, job: Job) {
        if let Some(jobs) = &self.jobs {
            // The thread only ends with the ferry.
            let _ = jobs.send(job);
        }
    }

    /// The ship of `handoff` left the universe with the players `crew`.
    pub fn send(&self, handoff: Box<Handoff>, crew: Crew) {
        self.give(Job::Ship(handoff, crew));
    }

    /// The universe took the ship in at `arrival`.
    pub fn took(&self, id: HandoffId, arrival: Box<Arrival>) {
        self.give(Job::Taken(id, arrival));
    }

    /// The universe turned the ship down.
    pub fn declined(&self, id: HandoffId) {
        self.give(Job::Declined(id));
    }

    /// The ship is back in the universe at `arrival`.
    pub fn took_back(&self, id: HandoffId, arrival: Box<Arrival>) {
        self.give(Job::Back(id, arrival));
    }

    /// The database has a save of the universe, which remembers `marks` of its handoffs.
    pub fn saved(&self, marks: HandoffMarks) {
        self.give(Job::Saved(Box::new(marks)));
    }

    /// The next news.
    pub fn poll(&self) -> Option<News> {
        self.news.try_recv().ok()
    }

    /// Waits for the next news, but not longer than `most`.
    pub fn wait(&self, most: Duration) -> Option<News> {
        self.news.recv_timeout(most).ok()
    }
}

impl Drop for Ferry {
    /// What the thread has is still written, unless the disk does not work.
    fn drop(&mut self) {
        self.stops.store(true, Ordering::Relaxed);
        self.jobs.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// What the thread knows.
struct Watch<S> {
    handoffs: Handoffs<S>,
    /// The number of its universe.
    own: u16,
    /// What the universe knew of its handoffs when the thread started.
    marks: HandoffMarks,
    /// The ships that the host was told of.
    offered: BTreeSet<HandoffId>,
    /// The ships that left and that have no answer yet.
    sent: BTreeMap<HandoffId, Crew>,
    /// The last trouble, so that the host is told only once of each.
    trouble: Option<String>,
    told: Sender<News>,
    stops: Arc<AtomicBool>,
}

impl<S: Store> Watch<S> {
    fn run(mut self, work: &Receiver<Job>) {
        loop {
            match work.recv_timeout(LOOKS_EVERY) {
                Ok(job) => self.work(job),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            let looked = self.look();
            self.note(looked);
        }
    }

    fn tell(&self, news: News) {
        // Nobody listens any more when the host ends.
        let _ = self.told.send(news);
    }

    /// Tells the host of trouble when it is new. Returns whether there is none.
    fn note(&mut self, done: Result<(), Failed>) -> bool {
        let trouble = done.err().map(|why| why.to_string());
        if trouble != self.trouble {
            self.trouble.clone_from(&trouble);
            if let Some(why) = &trouble {
                self.tell(News::Trouble(why.clone()));
            }
        }
        trouble.is_none()
    }

    /// Tries `write` until it works or the ferry ends.
    fn insist(
        &mut self,
        id: HandoffId,
        mut write: impl FnMut(&mut Handoffs<S>) -> Result<(), Failed>,
    ) {
        loop {
            let done = write(&mut self.handoffs);
            if self.note(done) {
                return self.tell(News::Settled(id));
            }
            if self.stops.load(Ordering::Relaxed) {
                return;
            }
            std::thread::sleep(TRIES_EVERY);
        }
    }

    fn work(&mut self, job: Job) {
        match job {
            Job::Ship(handoff, crew) => {
                let id = handoff.id;
                match self.handoffs.store_ship(&handoff, &crew) {
                    Ok(()) => {
                        self.sent.insert(id, crew);
                        self.tell(News::Settled(id));
                    }
                    Err(why) => self.tell(News::NotStored(handoff, why.to_string())),
                }
            }
            Job::Taken(id, arrival) => {
                self.insist(id, |handoffs| handoffs.store_taken(id, &arrival));
            }
            Job::Declined(id) => self.insist(id, |handoffs| handoffs.store_declined(id)),
            Job::Back(id, arrival) => {
                self.insist(id, |handoffs| handoffs.store_back(id, &arrival));
            }
            // After the next save it is tried again.
            Job::Saved(marks) => {
                let done = self.handoffs.saved(&marks);
                self.note(done);
            }
        }
    }

    /// Looks for ships that come and for answers.
    fn look(&mut self) -> Result<(), Failed> {
        let all = self.handoffs.all()?;
        self.offered.retain(|id| all.binary_search(id).is_ok());
        for id in &all {
            let is_known = self.marks.is_done(*id) || self.offered.contains(id);
            if id.to != self.own || is_known {
                continue;
            }
            // One that has an answer was carried out by `Handoffs::recover`.
            if self.handoffs.is_taken(*id)?.is_none() {
                let (handoff, crew) = self.handoffs.read_with_crew(*id)?;
                self.tell(News::Comes(Box::new(handoff), crew));
            }
            self.offered.insert(*id);
        }
        let sent: Vec<(HandoffId, Crew)> = (self.sent.iter())
            .map(|(id, crew)| (*id, crew.clone()))
            .collect();
        for (id, crew) in sent {
            // The files of a ship that came back stay until its universe has saved that. So a
            // ship without files was taken, and both universes have saved it already.
            let is_there = all.binary_search(&id).is_ok();
            let is_taken = match self.handoffs.is_taken(id)? {
                None if is_there => continue,
                answer => answer.unwrap_or(true),
            };
            let news = match is_taken {
                true => News::Taken(id, crew),
                false => News::Declined(Box::new(self.handoffs.read(id)?)),
            };
            self.sent.remove(&id);
            self.tell(news);
        }
        Ok(())
    }
}
