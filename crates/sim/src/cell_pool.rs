//! The threads on which the cells of a universe step side by side.
//!
//! Two cells share nothing that a tick changes. It therefore does not matter
//! for the result which of them is done first, or on which thread.

use std::any::Any;
use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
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
    /// While the same cells are active, each belongs to the same thread, because
    /// a thread keeps parts of its last snapshots (`Instances::of`). A thread
    /// begins with its own cells. Then it takes one that nobody has begun. That
    /// helps when there are more cells than threads, and when a busy machine
    /// starts a thread late. When `work` panics, the panic goes on in the caller,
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
        let (done, returned) = channel();
        let waiting = Arc::new(Mutex::new(Waiting {
            left: (0..cells.len()).collect(),
            cells: std::mem::take(cells).into_iter().map(Some).collect(),
            width,
            tools: Some((Arc::new(work), done)),
        }));
        for (own, worker) in (1..width).zip(&self.workers) {
            let waiting = Arc::clone(&waiting);
            let job = Box::new(move || work_on(&waiting, own));
            worker
                .send(job)
                .expect("the thread runs until it is let go");
        }
        work_on(&waiting, 0);
        let mut all = BTreeMap::new();
        let mut panicked: Option<Box<dyn Any + Send>> = None;
        for (id, cell, made) in returned {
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

/// A cell that is back, and what the work made of it.
type Returned<R> = (CellId, CellWorld, thread::Result<R>);

/// The cells that no thread has begun yet.
struct Waiting<W, R> {
    /// The places of these cells in `cells`, by rising number.
    left: Vec<usize>,
    /// All cells. There is nothing in the place of one that a thread has. A cell is large, so the
    /// others stay where they are when one is taken.
    cells: Vec<Option<(CellId, CellWorld)>>,
    /// How many threads there are.
    width: usize,
    /// The work and the way back to the caller. They go with the last cell. A
    /// thread that the system starts after that keeps nothing which the caller
    /// waits for.
    tools: Option<(Arc<W>, Sender<Returned<R>>)>,
}

/// Works on the cells of the thread `own`, and then on others that still wait.
fn work_on<W: Fn(&mut CellWorld) -> R, R>(waiting: &Mutex<Waiting<W, R>>, own: usize) {
    let next = || {
        let mut waiting = waiting
            .lock()
            .expect("no thread panics while it takes a cell");
        let (work, done) = match waiting.left.len() {
            1 => waiting.tools.take(),
            _ => waiting.tools.clone(),
        }?;
        let width = waiting.width;
        let mut places = waiting.left.iter().map(|place| place % width);
        let at = places.position(|thread| thread == own).unwrap_or(0);
        let place = waiting.left.remove(at);
        let cell = waiting.cells[place].take()?;
        Some((cell, work, done))
    };
    while let Some(((id, mut cell), work, done)) = next() {
        let made = catch_unwind(AssertUnwindSafe(|| work(&mut cell)));
        // What `work` shares with the caller is free again before the caller
        // hears of this cell.
        drop(work);
        let _ = done.send((id, cell, made));
    }
}
