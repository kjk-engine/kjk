//! The threads on which the cells of a universe step side by side.
//!
//! Two cells share nothing that a tick changes. It therefore does not matter
//! for the result which of them is done first, or on which thread.

use std::any::Any;
use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};
use std::thread;

use sim_core::CellId;

use crate::cell_world::CellWorld;

/// The most threads that step cells. The other cores of the machine are left
/// for the picture and the sound.
const MAX_THREADS: usize = 8;

type Cells = BTreeMap<CellId, CellWorld>;
type Job = Box<dyn FnOnce() + Send>;

/// The threads of one universe. They start when they are first needed and end
/// with the universe.
pub(crate) struct CellPool {
    /// How many cells are worked on at once, with the one on the thread of the
    /// caller.
    width: usize,
    /// The way to each thread. A thread ends when its `Sender` is gone.
    workers: Vec<Sender<Job>>,
}

impl Default for CellPool {
    fn default() -> Self {
        let cores = thread::available_parallelism().map_or(1, usize::from);
        Self::of_width(cores.min(MAX_THREADS))
    }
}

impl CellPool {
    /// A pool that works on up to `width` cells at once. With 1 it does one
    /// after the other on the thread of the caller.
    pub fn of_width(width: usize) -> Self {
        Self {
            width,
            workers: Vec::new(),
        }
    }

    /// Whether `cells` active cells will run across more than one thread.
    pub fn is_parallel(&self, cells: usize) -> bool {
        self.width.min(cells) >= 2
    }

    /// Does `work` on every cell and returns what it made of each.
    ///
    /// While the same cells are active, each is always on the same thread,
    /// because a thread keeps parts of its last snapshots
    /// (`Instances::of`). When `work` panics, the panic goes on in the caller,
    /// and all cells are back.
    pub fn each<R: Send + 'static>(
        &mut self,
        cells: &mut Cells,
        work: impl Fn(&mut CellWorld) -> R + Send + Sync + 'static,
    ) -> BTreeMap<CellId, R> {
        let width = self.start(cells.len());
        if width < 2 {
            return (cells.iter_mut())
                .map(|(id, cell)| (*id, work(cell)))
                .collect();
        }
        let work = Arc::new(work);
        let (done, others) = channel();
        let mut own = Vec::new();
        for (place, (id, mut cell)) in std::mem::take(cells).into_iter().enumerate() {
            let Some(worker) = (place % width).checked_sub(1) else {
                own.push((id, cell));
                continue;
            };
            let (work, done) = (Arc::clone(&work), done.clone());
            let job = move || {
                let made = catch_unwind(AssertUnwindSafe(|| work(&mut cell)));
                // What `work` shares with the caller is free again before the
                // caller hears of this cell.
                drop(work);
                let _ = done.send((id, cell, made));
            };
            (self.workers[worker].send(Box::new(job))).expect("the thread runs until it is let go");
        }
        drop(done);
        let own = own.into_iter().map(|(id, mut cell)| {
            let made = catch_unwind(AssertUnwindSafe(|| work(&mut cell)));
            (id, cell, made)
        });
        let mut all = BTreeMap::new();
        let mut panicked: Option<Box<dyn Any + Send>> = None;
        for (id, cell, made) in own.chain(others) {
            cells.insert(id, cell);
            match made {
                Ok(made) => {
                    all.insert(id, made);
                }
                Err(why) => panicked = Some(why),
            }
        }
        if let Some(why) = panicked {
            resume_unwind(why);
        }
        all
    }

    /// Starts the threads that `cells` cells need, and returns on how many
    /// threads they are worked on. When the system starts no more threads, the
    /// pool goes on with those it has.
    fn start(&mut self, cells: usize) -> usize {
        while self.workers.len() + 1 < self.width.min(cells) {
            let (jobs, waiting) = channel::<Job>();
            let name = format!("cells {}", self.workers.len() + 1);
            let thread = thread::Builder::new().name(name).spawn(move || {
                for job in waiting {
                    job();
                }
            });
            if let Err(error) = thread {
                eprintln!("universe: no more threads for its cells: {error}");
                self.width = self.workers.len() + 1;
                break;
            }
            self.workers.push(jobs);
        }
        self.width.min(cells)
    }
}
