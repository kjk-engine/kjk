//! Zero-hitch multi-cell `UniverseSlot` & persistent `UniverseStepper` worker (`PR 4.2`).
//!
//! Activates and demotes cells **in-band** on the dedicated `sim_worker` thread
//! without ever checking the [`sim::Universe`] back out to the main thread or
//! stalling the 125 Hz tick loop (`B4`, `M6`, `S6`, `S9`, `M4-15`).
//!
//! - The game's off-thread `StreamLoader` prepares campaign-independent `PreparedCellData`.
//! - Main thread sends [`UniverseStepCmd::ActivateCell`] / [`UniverseStepCmd::DemoteCell`]
//!   over the worker command channel.
//! - Worker instantiates/restores or demotes the cell in-band right on the commit
//!   tick, emits recorded [`sim::RecordedCellLifecycle`] actions (so replays obey
//!   the exact recorded cell layout regardless of local hardware tier — `S9`),
//!   and NEVER halts stepping on seamless crossings, activations, or demotions!

use std::collections::BTreeMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use sim::{
    CellFrame, CellId, Level, RecordedCellLifecycle, StepReason, TickInput, TransitionRule,
    Universe, UniverseStep, WorldConfig,
};

use crate::view::{Asks, UniverseView, Viewer};

/// Deterministic multi-tick spawn-script budget slicer for large first-visit
/// modules (`S6` — keeps every in-band tick under the 4 ms budget).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CellActivationPhase {
    #[default]
    Idle,
    /// Large module first-visit spawn scripts sliced deterministically across
    /// ticks before flipping the cell to `Active`.
    Spawning {
        cell_id: CellId,
        cursor: u32,
        total_ops: u32,
        budget_ops: u32,
    },
    Active {
        cell_id: CellId,
    },
}

impl CellActivationPhase {
    /// Starts a deterministic multi-tick spawn slice for `cell_id`.
    pub fn begin_spawning(cell_id: CellId, total_ops: u32, budget_ops: u32) -> Self {
        let budget = budget_ops.max(1);
        if total_ops == 0 {
            Self::Active { cell_id }
        } else {
            Self::Spawning {
                cell_id,
                cursor: 0,
                total_ops,
                budget_ops: budget,
            }
        }
    }

    /// Advances one deterministic slice, returning the `(start, end)` op range
    /// to execute this tick and transitioning to `Active` once complete.
    pub fn advance_slice(&mut self) -> Option<(u32, u32)> {
        match *self {
            Self::Spawning {
                cell_id,
                cursor,
                total_ops,
                budget_ops,
            } => {
                let end = cursor.saturating_add(budget_ops).min(total_ops);
                if end >= total_ops {
                    *self = Self::Active { cell_id };
                } else {
                    *self = Self::Spawning {
                        cell_id,
                        cursor: end,
                        total_ops,
                        budget_ops,
                    };
                }
                Some((cursor, end))
            }
            Self::Idle | Self::Active { .. } => None,
        }
    }

    pub fn is_active(&self) -> bool {
        matches!(self, Self::Active { .. })
    }
}

/// Multi-cell authority world slot (`PR 4.2` upgrade of `WorldSlot`).
///
/// Keeps the `Level` of every active cell readable on the main thread while
/// `Box<Universe>` is checked into the persistent `UniverseStepper` worker thread.
/// A level takes tens of megabytes, so it goes when its cell is stored.
pub struct UniverseSlot {
    universe: Option<Box<Universe>>,
    levels: BTreeMap<CellId, Level>,
    primary_cell: CellId,
}

impl UniverseSlot {
    pub fn new(universe: Universe, levels: BTreeMap<CellId, Level>) -> Self {
        let primary_cell = universe.primary_cell();
        Self {
            universe: Some(Box::new(universe)),
            levels,
            primary_cell,
        }
    }

    pub fn home(&self) -> bool {
        self.universe.is_some()
    }

    pub fn primary_cell(&self) -> CellId {
        match &self.universe {
            Some(u) => u.primary_cell(),
            None => self.primary_cell,
        }
    }

    pub fn level(&self, cell_id: CellId) -> Option<&Level> {
        self.levels.get(&cell_id)
    }

    pub fn levels(&self) -> &BTreeMap<CellId, Level> {
        &self.levels
    }

    pub fn universe(&self) -> Option<&Universe> {
        self.universe.as_deref()
    }

    pub fn universe_mut(&mut self) -> Option<&mut Universe> {
        self.universe.as_deref_mut()
    }

    fn take_universe(&mut self) -> Box<Universe> {
        let u = self
            .universe
            .take()
            .expect("UniverseSlot must be home to check into worker");
        self.primary_cell = u.primary_cell();
        // The host may have stored cells itself while the universe was home.
        self.levels.retain(|cell, _| u.cell(*cell).is_some());
        u
    }

    fn put_universe(&mut self, u: Box<Universe>) {
        self.primary_cell = u.primary_cell();
        self.universe = Some(u);
    }
}

/// Commands sent from the main thread to the persistent `UniverseStepper` worker (`B4`).
pub enum UniverseStepCmd {
    CheckIn {
        universe: Box<Universe>,
        generation: u64,
    },
    /// Deterministic in-band cell activation on the worker thread (`B4` / `M4-15`).
    ActivateCell {
        generation: u64,
        cell_id: CellId,
        frame: CellFrame,
        level: Box<Level>,
        config: Box<WorldConfig>,
        digest: [u8; 32],
    },
    /// Deterministic in-band O(1) incremental cell demotion on the worker thread (`S8` / `M4-15`).
    DemoteCell {
        generation: u64,
        cell_id: CellId,
    },
    /// Moves the origin of a cell between two ticks (`Universe::rebase_frame`).
    RebaseFrame {
        generation: u64,
        cell_id: CellId,
        steps: [i32; 3],
    },
    /// The host does not move the players of a cell to another module
    /// (`Universe::refuse_module_transition`).
    RefuseModule {
        generation: u64,
        cell_id: CellId,
    },
    StepTick {
        generation: u64,
        tick: u64,
        input: TickInput,
        msec: u32,
        reason: StepReason,
        /// What the host wants to know after the tick.
        asks: Option<Arc<Asks>>,
    },
    CheckOut,
}

/// Output of one worker-stepped multi-cell tick (`PR 4.2`).
pub struct UniverseStepped {
    pub generation: u64,
    pub step: Box<UniverseStep>,
    /// The universe after the tick, for a host that asked.
    pub view: Option<Box<UniverseView>>,
    /// Lifecycle actions executed in-band right before this tick (recorded in `.kjkr` — `S9`).
    pub lifecycle: Vec<RecordedCellLifecycle>,
    pub step_us: u64,
    /// The time to read `view`.
    pub view_us: u64,
    pub activate_us: u64,
    pub demote_us: u64,
    pub ended: bool,
}

/// What the worker tried when it failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tried {
    Activate,
    /// The cell still runs.
    Store,
    MoveOrigin,
    RefuseModule,
    Step,
}

/// What the worker could not do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub cell: CellId,
    pub tried: Tried,
    pub error: String,
}

enum UniverseWorkerEvent {
    Stepped(UniverseStepped),
    /// The cell is active, with this level.
    Activated(CellId, Box<Level>),
    /// The cell is not active any more.
    Demoted(CellId),
    CheckedOut(Box<Universe>),
    Failed(u64, Failure),
}

/// Whether a universe tick halts subsequent queued ticks (`PR 4.2` / `M6`).
///
/// Halts ONLY on universe-level tactical pause or a `StartNewModule` universe
/// transition barrier — NEVER on seamless portal crossings, cell activations,
/// or cell demotions! When only the players of one cell leave, the others play
/// on.
pub fn universe_ends(universe: &Universe, step: &UniverseStep) -> bool {
    let paused = universe.campaign().paused_by.is_some();
    let leaving = !universe.module_transitions().is_empty()
        || step
            .snapshots
            .get(&step.primary_cell)
            .is_some_and(|s| s.transition.is_some());
    paused || leaving && universe.transition_rule() == TransitionRule::Everybody
}

/// Persistent background worker thread stepping a multi-cell [`Universe`] with
/// zero-hitch in-band cell activation and demotion (`PR 4.2` / `B4` / `S9` / `M4-15` / `M8`).
pub struct UniverseStepper {
    tx: Option<Sender<UniverseStepCmd>>,
    rx: Mutex<Receiver<UniverseWorkerEvent>>,
    handle: Option<std::thread::JoinHandle<()>>,
    generation: u64,
    checked_in: bool,
    returned: Option<Box<Universe>>,
    in_flight: usize,
    errors: Vec<Failure>,
}

impl Default for UniverseStepper {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for UniverseStepper {
    fn drop(&mut self) {
        // M8 (Opus review): cleanly close command channel and join worker thread!
        self.tx.take();
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl UniverseStepper {
    pub fn new() -> Self {
        let (cmd_tx, cmd_rx) = channel::<UniverseStepCmd>();
        let (evt_tx, evt_rx) = channel::<UniverseWorkerEvent>();

        let handle = std::thread::Builder::new()
            .name("kjk-universe-worker".into())
            .spawn(move || worker_loop(cmd_rx, evt_tx))
            .expect("failed to spawn kjk-universe-worker thread");

        Self {
            tx: Some(cmd_tx),
            rx: Mutex::new(evt_rx),
            handle: Some(handle),
            generation: 0,
            checked_in: false,
            returned: None,
            in_flight: 0,
            errors: Vec::new(),
        }
    }

    /// Checks `slot`'s [`Universe`] into the persistent worker thread.
    pub fn check_in(&mut self, slot: &mut UniverseSlot) -> u64 {
        let u = slot.take_universe();
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        self.in_flight = 0;
        self.checked_in = true;
        self.returned = None;
        if let Some(tx) = &self.tx {
            let _ = tx.send(UniverseStepCmd::CheckIn {
                universe: u,
                generation,
            });
        }
        generation
    }

    /// Queues an in-band cell activation directly on the worker thread without
    /// checking out the `Universe` or halting the tick loop (`B4`). The slot has
    /// the level as soon as the host takes in that the cell is active.
    pub fn queue_activate_cell(
        &mut self,
        cell_id: CellId,
        frame: CellFrame,
        level: Level,
        config: WorldConfig,
        digest: [u8; 32],
    ) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(UniverseStepCmd::ActivateCell {
                generation: self.generation,
                cell_id,
                frame,
                level: Box::new(level),
                config: Box::new(config),
                digest,
            });
        }
    }

    /// Queues an in-band O(1) incremental cell demotion on the worker thread (`S8` / `B4`).
    pub fn queue_demote_cell(&mut self, cell_id: CellId) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(UniverseStepCmd::DemoteCell {
                generation: self.generation,
                cell_id,
            });
        }
    }

    /// Queues a move of the origin of `cell_id` by `steps` steps
    /// (`Universe::rebase_frame`). The recording gets it with the next tick.
    pub fn queue_rebase_frame(&mut self, cell_id: CellId, steps: [i32; 3]) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(UniverseStepCmd::RebaseFrame {
                generation: self.generation,
                cell_id,
                steps,
            });
        }
    }

    /// Queues that the players of `cell_id` are not moved to the module that a
    /// script there asked for (`Universe::refuse_module_transition`). The
    /// recording gets it with the next tick.
    pub fn queue_refuse_module(&mut self, cell_id: CellId) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(UniverseStepCmd::RefuseModule {
                generation: self.generation,
                cell_id,
            });
        }
    }

    /// Queues one authority tick on the checked-in `Universe`.
    pub fn queue_step(&mut self, tick: u64, input: TickInput, msec: u32, reason: StepReason) {
        self.queue_step_viewed(tick, input, msec, reason, None);
    }

    /// `queue_step` for a host that wants to know what `asks` says.
    pub fn queue_step_viewed(
        &mut self,
        tick: u64,
        input: TickInput,
        msec: u32,
        reason: StepReason,
        asks: Option<Arc<Asks>>,
    ) {
        if !self.checked_in {
            return;
        }
        self.in_flight += 1;
        if let Some(tx) = &self.tx {
            let _ = tx.send(UniverseStepCmd::StepTick {
                generation: self.generation,
                tick,
                input,
                msec,
                reason,
                asks,
            });
        }
    }

    /// Whether the worker has the universe. It returns it when a step panics.
    pub fn has_universe(&self) -> bool {
        self.checked_in
    }

    /// How many ticks the worker has not finished yet.
    pub fn in_flight(&self) -> usize {
        self.in_flight
    }

    fn events(&mut self) -> &mut Receiver<UniverseWorkerEvent> {
        self.rx
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Takes in one event from the worker thread, adding a finished tick to `stepped`.
    fn accept(
        &mut self,
        slot: &mut UniverseSlot,
        event: UniverseWorkerEvent,
        stepped: &mut Vec<UniverseStepped>,
    ) {
        match event {
            UniverseWorkerEvent::Activated(cell_id, level) => {
                slot.levels.insert(cell_id, *level);
            }
            UniverseWorkerEvent::Demoted(cell_id) => {
                slot.levels.remove(&cell_id);
            }
            UniverseWorkerEvent::Stepped(tick) => {
                if tick.generation == self.generation {
                    self.in_flight = self.in_flight.saturating_sub(1);
                    stepped.push(tick);
                }
            }
            UniverseWorkerEvent::Failed(generation, failure) => {
                if generation == self.generation {
                    self.errors.push(failure);
                }
            }
            // The worker steps nothing after it returns the universe, so no tick
            // that is still queued will ever arrive.
            UniverseWorkerEvent::CheckedOut(universe) => {
                self.checked_in = false;
                self.in_flight = 0;
                self.returned = Some(universe);
            }
        }
    }

    /// Non-blocking drain of all landed ticks. Never drops an unexpected `CheckedOut` (`M8`).
    pub fn drain(&mut self, slot: &mut UniverseSlot) -> Vec<UniverseStepped> {
        let mut stepped = Vec::new();
        while let Ok(event) = self.events().try_recv() {
            self.accept(slot, event, &mut stepped);
        }
        stepped
    }

    /// Waits until all currently queued `StepTick` orders have landed, or until the
    /// worker returns the universe because a tick panicked.
    pub fn wait_all(&mut self, slot: &mut UniverseSlot) -> Vec<UniverseStepped> {
        let mut stepped = self.drain(slot);
        while self.in_flight > 0
            && let Ok(event) = self.events().recv()
        {
            self.accept(slot, event, &mut stepped);
        }
        stepped
    }

    /// Checks the [`Universe`] back out to `slot` (e.g., on save, hard cut, or shutdown).
    /// Returns immediately if no universe is checked in (`M8`, never hangs forever!).
    pub fn check_out(&mut self, slot: &mut UniverseSlot) -> Vec<UniverseStepped> {
        let mut stepped = self.drain(slot);
        if self.checked_in
            && let Some(tx) = &self.tx
        {
            let _ = tx.send(UniverseStepCmd::CheckOut);
        }
        while self.checked_in
            && let Ok(event) = self.events().recv()
        {
            self.accept(slot, event, &mut stepped);
        }
        if let Some(universe) = self.returned.take() {
            slot.put_universe(universe);
        }
        stepped
    }

    pub fn take_errors(&mut self) -> Vec<Failure> {
        std::mem::take(&mut self.errors)
    }
}

/// Does `work` on the checked-in universe, if it is still the one of `generation`.
/// If `work` panics, the worker reports it for `cell` and returns the universe,
/// so that the host never loses it.
fn attempt<T>(
    current: &mut Option<(u64, Box<Universe>)>,
    events: &Sender<UniverseWorkerEvent>,
    (generation, cell, tried): (u64, CellId, Tried),
    task: &str,
    work: impl FnOnce(&mut Universe) -> T,
) -> Option<T> {
    let (_, universe) = (current.as_mut()).filter(|(checked_in, _)| *checked_in == generation)?;
    let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(universe))).ok();
    if done.is_none() {
        let error = format!("worker panicked while {task}");
        let failure = Failure { cell, tried, error };
        let _ = events.send(UniverseWorkerEvent::Failed(generation, failure));
        if let Some((_, universe)) = current.take() {
            let _ = events.send(UniverseWorkerEvent::CheckedOut(universe));
        }
    }
    done
}

/// Does `work` on a cell between two ticks ([`attempt`]), and reports its error
/// for that cell.
fn change_cell<T>(
    current: &mut Option<(u64, Box<Universe>)>,
    events: &Sender<UniverseWorkerEvent>,
    (generation, cell, tried): (u64, CellId, Tried),
    work: impl FnOnce(&mut Universe) -> Result<T, String>,
) -> Option<T> {
    let doing = match tried {
        Tried::Activate => "activating",
        Tried::Store => "demoting",
        Tried::MoveOrigin => "moving the origin of",
        Tried::RefuseModule => "refusing the new module of",
        Tried::Step => "stepping",
    };
    let task = format!("{doing} cell {}", cell.0);
    let done = attempt(current, events, (generation, cell, tried), &task, work)?;
    done.map_err(|error| {
        let failure = Failure { cell, tried, error };
        let _ = events.send(UniverseWorkerEvent::Failed(generation, failure));
    })
    .ok()
}

fn worker_loop(cmd_rx: Receiver<UniverseStepCmd>, evt_tx: Sender<UniverseWorkerEvent>) {
    let mut current: Option<(u64, Box<Universe>)> = None;
    let mut pending_lifecycle: Vec<RecordedCellLifecycle> = Vec::new();
    let mut pending_activate_us: u64 = 0;
    let mut pending_demote_us: u64 = 0;
    let mut viewer = Viewer::default();

    while let Ok(cmd) = cmd_rx.recv() {
        let t0 = Instant::now();
        match cmd {
            UniverseStepCmd::CheckIn {
                universe,
                generation,
            } => {
                current = Some((generation, universe));
                pending_lifecycle.clear();
                pending_activate_us = 0;
                pending_demote_us = 0;
            }
            UniverseStepCmd::ActivateCell {
                generation,
                cell_id,
                frame,
                level,
                config,
                digest,
            } => {
                let cell = (generation, cell_id, Tried::Activate);
                let done = change_cell(&mut current, &evt_tx, cell, |u| {
                    // A cell that is active already keeps the level that it has.
                    let new = u.cell(cell_id).is_none();
                    u.activate_cell(cell_id, frame, (*level).clone(), *config)?;
                    Ok(new)
                });
                if let Some(new) = done {
                    if new {
                        let _ = evt_tx.send(UniverseWorkerEvent::Activated(cell_id, level));
                    }
                    pending_activate_us =
                        pending_activate_us.saturating_add(t0.elapsed().as_micros() as u64);
                    pending_lifecycle.push(RecordedCellLifecycle::ActivateCell {
                        cell: cell_id,
                        frame,
                        digest,
                    });
                }
            }
            UniverseStepCmd::DemoteCell {
                generation,
                cell_id,
            } => {
                let cell = (generation, cell_id, Tried::Store);
                let done = change_cell(&mut current, &evt_tx, cell, |u| {
                    u.demote_cell(cell_id)
                        .map(|()| u.incremental_stash().universe_digest())
                });
                if let Some(digest) = done {
                    let _ = evt_tx.send(UniverseWorkerEvent::Demoted(cell_id));
                    pending_demote_us =
                        pending_demote_us.saturating_add(t0.elapsed().as_micros() as u64);
                    pending_lifecycle.push(RecordedCellLifecycle::DemoteCell {
                        cell: cell_id,
                        digest,
                    });
                }
            }
            UniverseStepCmd::RebaseFrame {
                generation,
                cell_id,
                steps,
            } => {
                let cell = (generation, cell_id, Tried::MoveOrigin);
                let done = change_cell(&mut current, &evt_tx, cell, |u| {
                    u.rebase_frame(cell_id, steps)
                });
                if done.is_some() {
                    pending_lifecycle.push(RecordedCellLifecycle::RebaseFrame {
                        cell: cell_id,
                        steps,
                    });
                }
            }
            UniverseStepCmd::RefuseModule {
                generation,
                cell_id,
            } => {
                let cell = (generation, cell_id, Tried::RefuseModule);
                let done = change_cell(&mut current, &evt_tx, cell, |u| {
                    Ok(u.refuse_module_transition(cell_id))
                });
                if done == Some(true) {
                    pending_lifecycle.push(RecordedCellLifecycle::RefuseModule { cell: cell_id });
                }
            }
            UniverseStepCmd::StepTick {
                generation,
                tick,
                input,
                msec,
                reason,
                asks,
            } => {
                let task = format!("stepping tick {tick}");
                let done = attempt(
                    &mut current,
                    &evt_tx,
                    (generation, CellId::ROOT, Tried::Step),
                    &task,
                    |u| {
                        let step = u.step(tick, &input, msec, reason);
                        let step_us = t0.elapsed().as_micros() as u64;
                        let ended = universe_ends(u, &step);
                        let crossed = !step.crossings.is_empty();
                        let view = asks
                            .map(|asks| Box::new(viewer.look(u, &step.snapshots, crossed, &asks)));
                        (step, step_us, ended, view)
                    },
                );
                if let Some((step, step_us, ended, view)) = done {
                    let _ = evt_tx.send(UniverseWorkerEvent::Stepped(UniverseStepped {
                        generation,
                        step: Box::new(step),
                        view,
                        lifecycle: std::mem::take(&mut pending_lifecycle),
                        step_us,
                        view_us: (t0.elapsed().as_micros() as u64).saturating_sub(step_us),
                        activate_us: std::mem::take(&mut pending_activate_us),
                        demote_us: std::mem::take(&mut pending_demote_us),
                        ended,
                    }));
                }
            }
            UniverseStepCmd::CheckOut => {
                if let Some((_, u)) = current.take() {
                    let _ = evt_tx.send(UniverseWorkerEvent::CheckedOut(u));
                }
            }
        }
    }
}
