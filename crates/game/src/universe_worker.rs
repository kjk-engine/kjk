//! Zero-hitch multi-cell `UniverseSlot` & persistent `UniverseStepper` worker (`PR 4.2`).
//!
//! Activates and demotes cells **in-band** on the dedicated `sim_worker` thread
//! without ever checking the [`sim::Universe`] back out to the main thread or
//! stalling the 125 Hz tick loop (`B4`, `M6`, `S6`, `S9`, `M4-15`).
//!
//! - Off-thread `StreamLoader` prepares campaign-independent [`crate::lifecycle::PreparedCellData`].
//! - Main thread sends [`UniverseStepCmd::ActivateCell`] / [`UniverseStepCmd::DemoteCell`]
//!   over the worker command channel.
//! - Worker instantiates/restores or demotes the cell in-band right on the commit
//!   tick, emits recorded [`sim::RecordedCellLifecycle`] actions (so replays obey
//!   the exact recorded cell layout regardless of local hardware tier — `S9`),
//!   and NEVER halts stepping on seamless crossings, activations, or demotions!

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::Instant;

use sim::{
    CellFrame, CellId, Level, RecordedCellLifecycle, StepReason, TickInput, Universe, UniverseStep,
    WorldConfig,
};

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
/// Keeps per-cell `Level`s readable on the main thread while `Box<Universe>` is
/// checked into the persistent `UniverseStepper` worker thread.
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

    pub fn register_level(&mut self, cell_id: CellId, level: Level) {
        self.levels.insert(cell_id, level);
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
    StepTick {
        generation: u64,
        tick: u64,
        input: TickInput,
        msec: u32,
        reason: StepReason,
    },
    CheckOut,
}

/// Output of one worker-stepped multi-cell tick (`PR 4.2`).
pub struct UniverseStepped {
    pub generation: u64,
    pub step: Box<UniverseStep>,
    /// Lifecycle actions executed in-band right before this tick (recorded in `.kjkr` — `S9`).
    pub lifecycle: Vec<RecordedCellLifecycle>,
    pub step_us: u64,
    pub activate_us: u64,
    pub demote_us: u64,
    pub ended: bool,
}

enum UniverseWorkerEvent {
    Stepped(UniverseStepped),
    CheckedOut(Box<Universe>),
    LifecycleError {
        generation: u64,
        cell_id: CellId,
        error: String,
    },
}

/// Whether a universe tick halts subsequent queued ticks (`PR 4.2` / `M6`).
///
/// Halts ONLY on universe-level tactical pause or a `StartNewModule` universe
/// transition barrier — NEVER on seamless portal crossings, cell activations,
/// or cell demotions!
pub fn universe_ends(universe: &Universe, step: &UniverseStep) -> bool {
    let paused = universe.campaign().paused_by.is_some();
    let hard_transition = universe.pending_module_transition().is_some()
        || step
            .snapshots
            .get(&step.primary_cell)
            .is_some_and(|s| s.transition.is_some());
    paused || hard_transition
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
    errors: Vec<(CellId, String)>,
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
    /// checking out the `Universe` or halting the tick loop (`B4`).
    pub fn queue_activate_cell(
        &mut self,
        slot: &mut UniverseSlot,
        cell_id: CellId,
        frame: CellFrame,
        level: Level,
        config: WorldConfig,
        digest: [u8; 32],
    ) {
        slot.register_level(cell_id, level.clone());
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

    /// Queues one authority tick on the checked-in `Universe`.
    pub fn queue_step(&mut self, tick: u64, input: TickInput, msec: u32, reason: StepReason) {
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
            });
        }
    }

    /// Non-blocking drain of all landed ticks. Never drops an unexpected `CheckedOut` (`M8`).
    pub fn drain(&mut self) -> Vec<UniverseStepped> {
        let mut out = Vec::new();
        let rx = self
            .rx
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        loop {
            match rx.try_recv() {
                Ok(UniverseWorkerEvent::Stepped(s)) => {
                    if s.generation == self.generation {
                        self.in_flight = self.in_flight.saturating_sub(1);
                        out.push(s);
                    }
                }
                Ok(UniverseWorkerEvent::LifecycleError {
                    generation,
                    cell_id,
                    error,
                }) => {
                    if generation == self.generation {
                        self.errors.push((cell_id, error));
                    }
                }
                Ok(UniverseWorkerEvent::CheckedOut(u)) => {
                    self.checked_in = false;
                    self.returned = Some(u);
                }
                Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
            }
        }
        out
    }

    /// Waits until all currently queued `StepTick` orders have landed.
    pub fn wait_all(&mut self) -> Vec<UniverseStepped> {
        let mut out = self.drain();
        let rx = self
            .rx
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        while self.in_flight > 0 {
            match rx.recv() {
                Ok(UniverseWorkerEvent::Stepped(s)) => {
                    if s.generation == self.generation {
                        self.in_flight = self.in_flight.saturating_sub(1);
                        out.push(s);
                    }
                }
                Ok(UniverseWorkerEvent::LifecycleError {
                    generation,
                    cell_id,
                    error,
                }) => {
                    if generation == self.generation {
                        self.errors.push((cell_id, error));
                    }
                }
                Ok(UniverseWorkerEvent::CheckedOut(u)) => {
                    self.checked_in = false;
                    self.returned = Some(u);
                    break;
                }
                Err(_) => break,
            }
        }
        out
    }

    /// Checks the [`Universe`] back out to `slot` (e.g., on save, hard cut, or shutdown).
    /// Returns immediately if no universe is checked in (`M8`, never hangs forever!).
    pub fn check_out(&mut self, slot: &mut UniverseSlot) -> Vec<UniverseStepped> {
        let mut landed = self.drain();
        if let Some(u) = self.returned.take() {
            slot.put_universe(u);
            self.checked_in = false;
            return landed;
        }
        if !self.checked_in {
            return landed;
        }
        if let Some(tx) = &self.tx {
            let _ = tx.send(UniverseStepCmd::CheckOut);
        }
        let rx = self
            .rx
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        while let Ok(evt) = rx.recv() {
            match evt {
                UniverseWorkerEvent::Stepped(s) => {
                    if s.generation == self.generation {
                        self.in_flight = self.in_flight.saturating_sub(1);
                        landed.push(s);
                    }
                }
                UniverseWorkerEvent::LifecycleError {
                    generation,
                    cell_id,
                    error,
                } => {
                    if generation == self.generation {
                        self.errors.push((cell_id, error));
                    }
                }
                UniverseWorkerEvent::CheckedOut(u) => {
                    slot.put_universe(u);
                    self.checked_in = false;
                    break;
                }
            }
        }
        landed
    }

    pub fn take_errors(&mut self) -> Vec<(CellId, String)> {
        std::mem::take(&mut self.errors)
    }
}

fn worker_loop(cmd_rx: Receiver<UniverseStepCmd>, evt_tx: Sender<UniverseWorkerEvent>) {
    let mut current: Option<(u64, Box<Universe>)> = None;
    let mut pending_lifecycle: Vec<RecordedCellLifecycle> = Vec::new();
    let mut pending_activate_us: u64 = 0;
    let mut pending_demote_us: u64 = 0;

    while let Ok(cmd) = cmd_rx.recv() {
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
                if let Some((cur_gen, u)) = current.as_mut()
                    && *cur_gen == generation
                {
                    let t0 = Instant::now();
                    match u.activate_cell(cell_id, frame, *level, *config) {
                        Ok(()) => {
                            pending_activate_us =
                                pending_activate_us.saturating_add(t0.elapsed().as_micros() as u64);
                            pending_lifecycle.push(RecordedCellLifecycle::ActivateCell {
                                cell: cell_id,
                                frame,
                                digest,
                            });
                        }
                        Err(error) => {
                            let _ = evt_tx.send(UniverseWorkerEvent::LifecycleError {
                                generation,
                                cell_id,
                                error,
                            });
                        }
                    }
                }
            }
            UniverseStepCmd::DemoteCell {
                generation,
                cell_id,
            } => {
                if let Some((cur_gen, u)) = current.as_mut()
                    && *cur_gen == generation
                {
                    let t0 = Instant::now();
                    match u.demote_cell(cell_id) {
                        Ok(()) => {
                            pending_demote_us =
                                pending_demote_us.saturating_add(t0.elapsed().as_micros() as u64);
                            let digest = u.incremental_stash().universe_digest();
                            pending_lifecycle.push(RecordedCellLifecycle::DemoteCell {
                                cell: cell_id,
                                digest,
                            });
                        }
                        Err(error) => {
                            let _ = evt_tx.send(UniverseWorkerEvent::LifecycleError {
                                generation,
                                cell_id,
                                error,
                            });
                        }
                    }
                }
            }
            UniverseStepCmd::StepTick {
                generation,
                tick,
                input,
                msec,
                reason,
            } => {
                if let Some((cur_gen, u)) = current.as_mut()
                    && *cur_gen == generation
                {
                    let t0 = Instant::now();
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        let step = u.step(tick, &input, msec, reason);
                        let ended = universe_ends(u, &step);
                        (step, ended)
                    }));
                    match result {
                        Ok((step, ended)) => {
                            let step_us = t0.elapsed().as_micros() as u64;
                            let lifecycle = std::mem::take(&mut pending_lifecycle);
                            let activate_us = std::mem::take(&mut pending_activate_us);
                            let demote_us = std::mem::take(&mut pending_demote_us);
                            let _ = evt_tx.send(UniverseWorkerEvent::Stepped(UniverseStepped {
                                generation,
                                step: Box::new(step),
                                lifecycle,
                                step_us,
                                activate_us,
                                demote_us,
                                ended,
                            }));
                        }
                        Err(_) => {
                            // M8: panic safety — report error and return universe cleanly!
                            let _ = evt_tx.send(UniverseWorkerEvent::LifecycleError {
                                generation,
                                cell_id: CellId::ROOT,
                                error: format!("worker panicked while stepping tick {tick}"),
                            });
                            if let Some((_, boxed)) = current.take() {
                                let _ = evt_tx.send(UniverseWorkerEvent::CheckedOut(boxed));
                            }
                        }
                    }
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
