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

use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use sim::action::Action;
use sim::handoff::{Arrival, Handoff, HandoffId, HandoffRefused};
use sim::{
    CellFrame, CellId, Level, NewCharacter, RecordedCellLifecycle, Seat, SimId, StepReason,
    TickInput, TransitionRule, Universe, UniverseStep, WorldConfig,
};

use crate::view::{Asks, UniverseView, Viewer};

/// The level for an inside that comes with a ship.
pub struct ForInside {
    /// The number that the game has for the cell of this area. Without one the area keeps the
    /// number that it has.
    pub cell: Option<CellId>,
    pub level: Level,
}

/// Why a ship cannot go to another universe with the area that is inside of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoArea {
    /// The universe that it wants to go to.
    pub to: u16,
    /// The module of the area.
    pub module: String,
    /// The other universe has the area already. Otherwise its server does not have it at all.
    pub is_taken: bool,
    /// The players on board.
    pub crew: Vec<Seat>,
}

/// What the worker does with ships that go to another universe or come from one, between
/// two ticks.
pub enum Sail {
    /// The ship `lead` leaves for the universe `to` (`Universe::hand_off`). It has tried that
    /// for `waited_ms`, and gives up when this is too long (`Universe::gives_up`).
    Leave {
        lead: SimId,
        to: u16,
        waited_ms: u64,
    },
    /// The ship `lead` cannot leave for the universe `to` now, because the server of that universe
    /// does not run. Like `Leave` it gives up when it has waited for too long.
    Wait {
        lead: SimId,
        to: u16,
        waited_ms: u64,
    },
    /// The ship comes from another universe (`Universe::take_in`). Its players get the seats
    /// `seats`, by those that they had. Of these, only the seats `left` can have a character.
    /// Their players are gone. `levels` are those of its insides.
    /// The universe makes some insides by itself, and there is none for these.
    Come {
        handoff: Arc<Handoff>,
        seats: BTreeMap<Seat, Seat>,
        left: BTreeSet<Seat>,
        levels: Vec<Option<ForInside>>,
    },
    /// The ship comes back to the universe that it left.
    Return {
        handoff: Arc<Handoff>,
        levels: Vec<Option<ForInside>>,
    },
    /// The universe does not take the ship (`Universe::turn_down`).
    TurnDown(HandoffId),
    /// The journey of the ship `lead` to another universe ends here (`Universe::interrupt_travel`),
    /// because that universe cannot take the area inside of it.
    Stop { lead: SimId, why: Box<NoArea> },
}

/// What became of a [`Sail`].
#[derive(Debug)]
pub enum Sailed {
    /// The ship left. Only the host has it now.
    Left(Box<Handoff>),
    /// The ship did not leave.
    Stayed {
        lead: SimId,
        why: HandoffRefused,
    },
    /// The ship goes on waiting ([`Sail::Wait`]).
    Waits,
    /// The ship has tried for too long. Its journey ends in this universe.
    GaveUp {
        lead: SimId,
        to: u16,
    },
    /// The ship is in the universe at `arrival`. `insides` are the frames of its insides.
    Came {
        id: HandoffId,
        arrival: Box<Arrival>,
        insides: Vec<CellFrame>,
    },
    /// The ship did not come. `seated` are the seats that have a character.
    NotCome {
        id: HandoffId,
        why: HandoffRefused,
        seated: Vec<Seat>,
    },
    TurnedDown(HandoffId),
    /// The journey ended ([`Sail::Stop`]). Without a reason the ship was on no journey any more.
    Stopped {
        lead: SimId,
        why: Option<Box<NoArea>>,
    },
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
    /// The host cannot load a module that players wait for (`Universe::refuse_module`).
    RefuseNamedModule {
        generation: u64,
        module: String,
    },
    /// A new player gets a character (`Universe::add_character`).
    AddCharacter {
        generation: u64,
        seat: Seat,
        new: Box<NewCharacter>,
    },
    /// Something with a ship that goes to another universe or comes from one.
    Sail {
        generation: u64,
        sail: Sail,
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
    /// The answers of the project to trades of mods. They belong into a later tick.
    pub approvals: Vec<Action>,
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
    AddCharacter(Seat),
    Sail,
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
    Sailed(Sailed),
    CheckedOut(Box<Universe>),
    Failed(u64, Failure),
}

/// Whether a universe tick halts subsequent queued ticks (`PR 4.2` / `M6`).
///
/// Halts ONLY on universe-level tactical pause or a `StartNewModule` universe
/// transition barrier — NEVER on seamless portal crossings, cell activations,
/// or cell demotions! When only the players of one cell leave, the others play
/// on. A universe that brings its players to another module itself never stops for that.
pub fn universe_ends(universe: &Universe, step: &UniverseStep) -> bool {
    let paused = universe.campaign().paused_by.is_some();
    let leaving = !universe.module_transitions().is_empty()
        || step
            .snapshots
            .get(&step.primary_cell)
            .is_some_and(|s| s.transition.is_some());
    let stops =
        !universe.moves_players() && universe.transition_rule() == TransitionRule::Everybody;
    paused || leaving && stops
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
    /// How many [`Sail`]s the worker has not finished, and what became of the others.
    sailing: usize,
    sailed: Vec<Sailed>,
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
            sailing: 0,
            sailed: Vec::new(),
            errors: Vec::new(),
        }
    }

    /// Checks `slot`'s [`Universe`] into the persistent worker thread.
    pub fn check_in(&mut self, slot: &mut UniverseSlot) -> u64 {
        let u = slot.take_universe();
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        self.in_flight = 0;
        self.sailing = 0;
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

    /// Queues that nobody goes to `module`, because it cannot be loaded
    /// (`Universe::refuse_module`). The recording gets it with the next tick.
    pub fn queue_refuse_named_module(&mut self, module: String) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(UniverseStepCmd::RefuseNamedModule {
                generation: self.generation,
                module,
            });
        }
    }

    /// Queues that the new player in `seat` gets a character (`Universe::add_character`). The
    /// recording gets it with the next tick.
    pub fn queue_add_character(&mut self, seat: Seat, new: NewCharacter) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(UniverseStepCmd::AddCharacter {
                generation: self.generation,
                seat,
                new: Box::new(new),
            });
        }
    }

    /// Queues something with a ship that goes to another universe or comes from one. The
    /// recording gets it with the next tick. The answer is false when the worker has no
    /// universe.
    pub fn queue_sail(&mut self, sail: Sail) -> bool {
        if let Some(tx) = self.tx.as_ref().filter(|_| self.checked_in) {
            self.sailing += 1;
            let _ = tx.send(UniverseStepCmd::Sail {
                generation: self.generation,
                sail,
            });
        }
        self.checked_in
    }

    /// What became of the ships since the last call.
    pub fn take_sailed(&mut self) -> Vec<Sailed> {
        std::mem::take(&mut self.sailed)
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
            UniverseWorkerEvent::Sailed(sailed) => {
                self.sailing = self.sailing.saturating_sub(1);
                self.sailed.push(sailed);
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
                self.sailing = 0;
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

    /// Waits until all currently queued `StepTick` and `Sail` orders have landed, or until the
    /// worker returns the universe because a tick panicked.
    pub fn wait_all(&mut self, slot: &mut UniverseSlot) -> Vec<UniverseStepped> {
        let mut stepped = self.drain(slot);
        while self.in_flight + self.sailing > 0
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
        Tried::AddCharacter(_) => "adding a character to",
        Tried::Sail => "moving a ship of",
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

/// Does `sail` with `universe`. What changed is added to `lifecycle`.
fn sail_on(
    universe: &mut Universe,
    sail: Sail,
    events: &Sender<UniverseWorkerEvent>,
    lifecycle: &mut Vec<RecordedCellLifecycle>,
) -> Sailed {
    match sail {
        Sail::Leave {
            lead,
            to,
            waited_ms,
        }
        | Sail::Wait {
            lead,
            to,
            waited_ms,
        } if universe.gives_up(lead, waited_ms) => {
            lifecycle.push(RecordedCellLifecycle::InterruptTravel { ship: lead });
            Sailed::GaveUp { lead, to }
        }
        Sail::Wait { .. } => Sailed::Waits,
        Sail::Leave { lead, to, .. } => match universe.hand_off(lead, to) {
            Ok(handoff) => {
                for inside in &handoff.left.insides {
                    let _ = events.send(UniverseWorkerEvent::Demoted(*inside));
                }
                lifecycle.push(RecordedCellLifecycle::HandOff { lead, to });
                Sailed::Left(Box::new(handoff))
            }
            Err(why) => Sailed::Stayed { lead, why },
        },
        Sail::Come {
            handoff,
            seats,
            left,
            levels,
        } => {
            // The host does not know of every character before its first try.
            let is_new =
                |seat: &&Seat| universe.seat_cell(**seat).is_some() && !left.contains(*seat);
            let arrival = match seats.values().find(is_new) {
                Some(seat) => Err(HandoffRefused::Seat(*seat)),
                None => universe.arrival_with(&handoff, seats),
            };
            come_in(universe, &handoff, arrival, levels, events, lifecycle)
        }
        Sail::Return { handoff, levels } => {
            // Another character can have the seat of somebody by now. The universe can also
            // have started again since, and have given the numbers of the cells to others.
            let left = &handoff.left;
            let mut cells = left.insides.iter().chain([&left.cell]);
            let is_gone = handoff.travels && cells.any(|cell| universe.frames().contains_key(cell))
                || handoff
                    .seats()
                    .any(|seat| universe.seat_cell(seat).is_some());
            let arrival = match is_gone {
                true => universe.arrival_of(&handoff),
                false => Ok(left.clone()),
            };
            come_in(universe, &handoff, arrival, levels, events, lifecycle)
        }
        Sail::TurnDown(handoff) => {
            universe.turn_down(handoff);
            lifecycle.push(RecordedCellLifecycle::TurnDown { handoff });
            Sailed::TurnedDown(handoff)
        }
        Sail::Stop { lead, why } => {
            let ends = universe.interrupt_travel(lead);
            if ends {
                lifecycle.push(RecordedCellLifecycle::InterruptTravel { ship: lead });
            }
            let why = ends.then_some(why);
            Sailed::Stopped { lead, why }
        }
    }
}

/// The ship of `handoff` comes into `universe` at `arrival`.
fn come_in(
    universe: &mut Universe,
    handoff: &Handoff,
    arrival: Result<Arrival, HandoffRefused>,
    levels: Vec<Option<ForInside>>,
    events: &Sender<UniverseWorkerEvent>,
    lifecycle: &mut Vec<RecordedCellLifecycle>,
) -> Sailed {
    let id = handoff.id;
    let came = arrival.and_then(|mut arrival| {
        if levels.len() != arrival.insides.len() {
            return Err(HandoffRefused::Damaged(
                "the ship has another number of insides".to_string(),
            ));
        }
        let mut known: BTreeMap<CellId, Level> = BTreeMap::new();
        for (cell, own) in arrival.insides.iter_mut().zip(levels) {
            if let Some(own) = own {
                *cell = own.cell.unwrap_or(*cell);
                known.insert(*cell, own.level);
            }
        }
        let levels = known;
        universe.take_in(handoff, &arrival, |cell| levels[&cell].clone())?;
        Ok((arrival, levels))
    });
    let (arrival, levels) = match came {
        Ok(came) => came,
        Err(why) => {
            let seats = (0..universe.campaign().seats_held).map(Seat);
            let seated = seats.filter(|seat| universe.seat_cell(*seat).is_some());
            return Sailed::NotCome {
                id,
                why,
                seated: seated.collect(),
            };
        }
    };
    for (cell, level) in levels {
        let _ = events.send(UniverseWorkerEvent::Activated(cell, Box::new(level)));
    }
    let frames = universe.frames();
    let insides = arrival.insides.iter();
    let insides = insides.filter_map(|cell| frames.get(cell).copied());
    lifecycle.push(RecordedCellLifecycle::TakeIn {
        handoff: handoff.encode().into(),
        arrival: Box::new(arrival.clone()),
    });
    Sailed::Came {
        id,
        insides: insides.collect(),
        arrival: Box::new(arrival),
    }
}

fn worker_loop(cmd_rx: Receiver<UniverseStepCmd>, evt_tx: Sender<UniverseWorkerEvent>) {
    let mut current: Option<(u64, Box<Universe>)> = None;
    let mut pending_lifecycle: Vec<RecordedCellLifecycle> = Vec::new();
    let mut pending_activate_us: u64 = 0;
    let mut pending_demote_us: u64 = 0;
    let mut viewer = Viewer::default();
    let mut desk = sim::TradeDesk::of_project();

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
            UniverseStepCmd::RefuseNamedModule { generation, module } => {
                let cell = (generation, CellId::ROOT, Tried::RefuseModule);
                let done =
                    change_cell(
                        &mut current,
                        &evt_tx,
                        cell,
                        |u| Ok(u.refuse_module(&module)),
                    );
                if done == Some(true) {
                    pending_lifecycle.push(RecordedCellLifecycle::RefuseNamedModule { module });
                }
            }
            UniverseStepCmd::AddCharacter {
                generation,
                seat,
                new,
            } => {
                let cell = (generation, new.cell, Tried::AddCharacter(seat));
                let done =
                    change_cell(&mut current, &evt_tx, cell, |u| u.add_character(seat, &new));
                if done.is_some() {
                    pending_lifecycle.push(RecordedCellLifecycle::AddCharacter { seat, new });
                }
            }
            UniverseStepCmd::Sail { generation, sail } => {
                let doing = (generation, CellId::ROOT, Tried::Sail);
                let task = "moving a ship to or from another universe";
                let done = attempt(&mut current, &evt_tx, doing, task, |u| {
                    sail_on(u, sail, &evt_tx, &mut pending_lifecycle)
                });
                if let Some(sailed) = done {
                    let _ = evt_tx.send(UniverseWorkerEvent::Sailed(sailed));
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
                        let approvals = match &mut desk {
                            Some(desk) => desk.look(u.held_trades()),
                            None => Vec::new(),
                        };
                        (step, step_us, ended, view, approvals)
                    },
                );
                if let Some((step, step_us, ended, view, approvals)) = done {
                    let _ = evt_tx.send(UniverseWorkerEvent::Stepped(UniverseStepped {
                        generation,
                        step: Box::new(step),
                        view,
                        approvals,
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
