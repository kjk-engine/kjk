//! The loop of a host whose universe has several active cells.
//!
//! [`UniverseHost`] connects the universe on its worker thread with a
//! [`Server`]. The caller has the server and calls [`UniverseHost::turn`] as
//! often as it can. One tick goes through these steps:
//!
//! 1. The host reads the players' commands and actions for the tick
//!    (`Server::commands_for`, `Server::actions`). The server's own
//!    `Action::CellReady` is among the actions.
//! 2. The worker steps the universe and reads what the players need to know of
//!    it ([`UniverseView`]).
//! 3. The host passes the snapshots, the frames, the portals and the crossings
//!    to `Server::stepped_universe`.
//! 4. Every `INTEREST_EVERY` ticks, and after a crossing, it passes the cells
//!    that each player needs to `Server::set_interest`.
//! 5. It asks [`Cells`] which cells become active or are stored. A cell that a
//!    player has or needs is never stored.
//!
//! The crate has no window, so the same loop runs in the game and on a server.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

use net::NetTime;
use net::session::cells_msg::CellPlace;
use net::session::msg::Message;
use net::session::server::{CellAbout, CellsStep, GroupMove, MAX_WAITING_ACTIONS, Server};
use sim::action::Action;
use sim::interest::{AddedInterest, SeatInterest};
use sim::notice::Notice;
use sim::{
    CellFrame, CellId, CrossingEntry, InternId, Level, Seat, Snapshot, StepReason, TickInput,
    TickRate, Universe, WorldConfig,
};

use crate::keeper::{Keeper, Kept};
use crate::stepper::{UniverseSlot, UniverseStepped, UniverseStepper};
use crate::storage::{Guest, Reason};
use crate::view::{Asks, Leaving, UniverseView, Viewer};

/// The cells of the players are read once in so many ticks.
const INTEREST_EVERY: u64 = 8;
/// A host that is this far behind its clock does not catch up. It goes on from
/// the time that it is.
const MAX_BEHIND_US: u64 = 200_000;

/// A cell that players have or need.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Used {
    /// The character of a player is there.
    pub occupied: bool,
    /// The character of a player stands in a doorway to it.
    pub waited_for: bool,
}

/// A cell that becomes active.
pub struct NewCell {
    pub cell: CellId,
    pub frame: CellFrame,
    pub level: Level,
    pub config: WorldConfig,
    /// What the recording compares the level with.
    pub digest: [u8; 32],
}

/// What changes before the next tick.
pub enum CellChange {
    Activate(Box<NewCell>),
    /// The cell is stored. The host does not do it while a player uses the cell.
    Store(CellId),
    /// The origin of the cell moves by so many steps (`Universe::rebase_frame`).
    MoveOrigin {
        cell: CellId,
        steps: [i32; 3],
    },
}

/// The cells of a game: what they are, and when they run.
pub trait Cells: Send {
    /// What the players are told of `cell`. There is no answer for a cell that
    /// the game does not know, or not yet. The host then asks again.
    fn about(&mut self, cell: CellId) -> Option<CellAbout>;

    /// Which cells change before the next tick, after `tick`. `used` are the
    /// cells that players have or need, and `active` are those that run.
    fn choose(
        &mut self,
        tick: u64,
        used: &BTreeMap<CellId, Used>,
        active: &BTreeSet<CellId>,
    ) -> Vec<CellChange>;

    /// Ships fly down to these areas, which are records of the kind `site`. The game loads
    /// them when it can. A ship waits above an area until then. This is said before each
    /// `choose` as long as such a ship is there.
    fn sites_wanted(&mut self, sites: &[InternId]) {
        let _ = sites;
    }

    /// `cell` did not become active, or was not stored.
    fn failed(&mut self, cell: CellId, error: &str);

    /// Whether an action of a player is taken while somebody holds the game. A
    /// game with mods also lets through the actions of its mods that may.
    fn passes_break(&self, seat: Seat, action: &Action) -> bool {
        sim::party::passes_break(seat, action)
    }
}

/// What the caller has to know.
#[derive(Debug)]
pub enum HostEvent {
    /// A cell did not become active, or was not stored. If a step panicked, the
    /// error is for the root cell, and the universe takes no more ticks. The
    /// caller then stops this host.
    Failed { cell: CellId, error: String },
    /// A script starts a new module for all players. The universe stands still.
    /// The caller stops this host (`UniverseHost::stop`) and installs the module.
    NewModule { module: String, waypoint: String },
    /// A script wanted to start a new module for some of the players. They stay
    /// where they are, and everybody plays on.
    Refused { module: String, why: GroupMove },
    /// Something to tell a player in words, which only the game has.
    Notice {
        seat: Seat,
        cell: CellId,
        notice: Notice,
    },
    /// What became of a copy for the database ([`UniverseHost::save_with`]). When another
    /// process has the universe, it takes no more ticks, and the caller stops this host.
    Kept(Kept),
}

/// A finished tick, for a recording and for measurements.
pub struct Landed {
    pub tick: u64,
    pub msec: u32,
    pub input: TickInput,
    pub stepped: UniverseStepped,
    /// Where the cells that run are after the tick. The inside of a ship moves
    /// with the ship.
    pub frames: BTreeMap<CellId, CellFrame>,
}

/// What a tick left, for the server.
struct Moment<'a> {
    tick: u64,
    time_ms: u64,
    primary: CellId,
    snapshots: &'a BTreeMap<CellId, Arc<Snapshot>>,
    crossings: &'a [CrossingEntry],
}

/// Whether the universe takes the next tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Running,
    /// This player holds the game.
    Paused(Seat),
    /// A script starts a new module for everybody, or a step panicked. Nothing
    /// more happens in this universe.
    Over,
}

/// A universe on its worker thread, with the clock that steps it.
pub struct UniverseHost {
    slot: UniverseSlot,
    stepper: UniverseStepper,
    cells: Box<dyn Cells>,
    rate: TickRate,
    state: State,
    /// The last tick that was queued.
    tick: u64,
    /// A tick, and when it was due. The later ones follow from it.
    clock: Option<(u64, NetTime)>,
    /// What the ticks that the worker has not finished were queued with.
    queued: VecDeque<(u64, u32, TickInput)>,
    /// What waits until a break ends.
    after_break: Vec<(Seat, Action)>,
    /// What the project says about trades of mods, for the next tick.
    approvals: Vec<Action>,
    asks: Arc<Asks>,
    /// The cells of the players are read after the next tick in any case.
    asks_now: bool,
    /// The cells of the players in the last interest.
    needed: BTreeMap<CellId, Used>,
    /// The cells that the server knows.
    described: BTreeSet<CellId>,
    active: BTreeSet<CellId>,
    /// The active cells that the universe itself makes and stores, each with the
    /// cell of the game that it is like.
    living: BTreeMap<CellId, CellId>,
    /// Those of them that are like an area but are open space.
    over_areas: BTreeSet<CellId>,
    /// The cells with the character of a player, who can have lost the connection.
    held: BTreeSet<CellId>,
    refused: Vec<Leaving>,
    events: VecDeque<HostEvent>,
    keeper: Option<Keeper>,
}

impl UniverseHost {
    /// Takes `universe`, and tells `server` how it is before the first tick,
    /// unless the server knows it from an install (`Server::installed`). From
    /// now on a portal waits until the client of the player has the cell behind
    /// it.
    pub fn start(
        now: NetTime,
        server: &mut Server,
        mut universe: Universe,
        cells: Box<dyn Cells>,
        added: AddedInterest,
    ) -> UniverseHost {
        universe.set_portals_wait(true);
        let ids = universe.active_cell_ids();
        let snapshots: BTreeMap<_, _> = (ids.iter())
            .filter_map(|id| Some((*id, universe.cell_mut(*id)?.shared_snapshot())))
            .collect();
        let moment = Moment {
            tick: snapshots.values().map(|cell| cell.tick).max().unwrap_or(0),
            time_ms: universe.campaign().clock.time_ms,
            primary: universe.primary_cell(),
            snapshots: &snapshots,
            crossings: &[],
        };
        server.set_hidden(added.hidden.clone());
        let asks = Arc::new(Asks {
            seats: seats_of(server),
            added: Arc::new(added),
            interest: true,
            copy: false,
        });
        let view = Viewer::default().look(&mut universe, &snapshots, false, &asks);
        let levels = (ids.iter())
            .filter_map(|id| Some((*id, universe.cell(*id)?.sim().level().clone())))
            .collect();
        let mut host = UniverseHost {
            slot: UniverseSlot::new(universe, levels),
            stepper: UniverseStepper::new(),
            cells,
            rate: TickRate::default(),
            state: State::Running,
            tick: moment.tick,
            clock: None,
            queued: VecDeque::new(),
            after_break: Vec::new(),
            approvals: Vec::new(),
            asks,
            asks_now: false,
            needed: BTreeMap::new(),
            described: BTreeSet::new(),
            active: BTreeSet::new(),
            living: BTreeMap::new(),
            over_areas: BTreeSet::new(),
            held: BTreeSet::new(),
            refused: Vec::new(),
            events: VecDeque::new(),
            keeper: None,
        };
        host.stepper.check_in(&mut host.slot);
        if server.newest_tick() < Some(moment.tick) {
            host.tell(now, server, &TickInput::default(), &moment, view);
        }
        host
    }

    /// The last tick that was queued.
    pub fn tick(&self) -> u64 {
        self.tick
    }

    /// The cells that ran in the last finished tick.
    pub fn active(&self) -> &BTreeSet<CellId> {
        &self.active
    }

    /// How many actions wait until a break ends.
    pub fn waiting(&self) -> usize {
        self.after_break.len()
    }

    /// Changes what the host adds to the interest of its players.
    pub fn add_interest(&mut self, server: &mut Server, added: AddedInterest) {
        server.set_hidden(added.hidden.clone());
        Arc::make_mut(&mut self.asks).added = Arc::new(added);
        self.asks_now = true;
    }

    /// From now on `keeper` saves the universe while the game goes on.
    pub fn save_with(&mut self, now: NetTime, server: &mut Server, keeper: Keeper) -> Vec<Landed> {
        let (_, landed) =
            self.with_universe(now, server, |universe| universe.keep_mod_events(true));
        self.keeper = Some(keeper);
        landed
    }

    /// The universe is saved soon because of `reason`.
    pub fn save_soon(&mut self, reason: Reason) {
        if let Some(keeper) = &mut self.keeper {
            keeper.note(reason);
        }
    }

    /// Saves the universe and waits for it, for example before the server stops. What became
    /// of it is an event.
    pub fn save_now(&mut self, now: NetTime, server: &mut Server) -> Vec<Landed> {
        if self.keeper.is_none() {
            return Vec::new();
        }
        let (copy, landed) = self.with_universe(now, server, Universe::checkpoint);
        if let (Some(keeper), Some(copy)) = (&mut self.keeper, copy) {
            let mut kept = Vec::from_iter(keeper.wait());
            if !kept.contains(&Kept::Superseded) {
                keeper.keep(copy, guests_of(server));
                kept.extend(keeper.wait());
            }
            kept.into_iter().for_each(|kept| self.note_kept(kept));
        }
        landed
    }

    fn note_kept(&mut self, kept: Kept) {
        if kept == Kept::Superseded {
            self.state = State::Over;
        }
        self.events.push_back(HostEvent::Kept(kept));
    }

    /// The next thing that the caller has to know.
    pub fn poll_event(&mut self) -> Option<HostEvent> {
        self.events.pop_front()
    }

    /// Takes the ticks that the worker finished, and queues the next one when it
    /// is due.
    pub fn turn(&mut self, now: NetTime, server: &mut Server) -> Vec<Landed> {
        let stepped = self.stepper.drain(&mut self.slot);
        let landed = self.land(now, server, stepped);
        if let Some(kept) = self.keeper.as_mut().and_then(Keeper::poll) {
            self.note_kept(kept);
        }
        self.queue_due(now, server);
        landed
    }

    /// Waits for the ticks that are queued, and takes them.
    pub fn wait(&mut self, now: NetTime, server: &mut Server) -> Vec<Landed> {
        let stepped = self.stepper.wait_all(&mut self.slot);
        self.land(now, server, stepped)
    }

    /// Waits for the ticks that are queued, and lets the caller read or change
    /// the universe, for example to save the game. A recording begins again
    /// afterwards, because it has neither what `act` changed nor the cells that
    /// changed since the last tick.
    pub fn with_universe<R>(
        &mut self,
        now: NetTime,
        server: &mut Server,
        act: impl FnOnce(&mut Universe) -> R,
    ) -> (Option<R>, Vec<Landed>) {
        let landed = self.wait(now, server);
        self.stepper.check_out(&mut self.slot);
        let done = self.slot.universe_mut().map(act);
        if done.is_some() {
            self.stepper.check_in(&mut self.slot);
        }
        (done, landed)
    }

    /// Ends the loop. The universe is as it was after the last tick.
    pub fn stop(mut self, now: NetTime, server: &mut Server) -> (UniverseSlot, Vec<Landed>) {
        let stepped = self.stepper.check_out(&mut self.slot);
        let landed = self.land(now, server, stepped);
        (self.slot, landed)
    }

    /// When the next tick is due. None while the universe stands still.
    pub fn next_due(&self) -> Option<NetTime> {
        let (from, at) = self.clock?;
        let since = self.rate.time_ms(self.tick + 1) - self.rate.time_ms(from);
        (self.state == State::Running).then(|| at.plus(since * 1_000))
    }

    // -----------------------------------------------------------------
    // Before a tick.

    /// Queues the next tick when it is due and the worker is free. So the
    /// commands of a tick are read as late as possible.
    fn queue_due(&mut self, now: NetTime, server: &mut Server) {
        if self.stepper.in_flight() > 0 || !self.goes(now, server) {
            return;
        }
        let tick = self.tick + 1;
        let paused = match self.state {
            State::Paused(by) => Some(by),
            _ => None,
        };
        if paused.is_none() {
            let due = *self.clock.get_or_insert((tick, now));
            let at = self.next_due().unwrap_or(due.1);
            if now < at {
                return;
            }
            if now.since(at) > MAX_BEHIND_US {
                self.clock = Some((tick, now));
            }
        }
        let mut input = server.commands_for(tick);
        for (seat, action) in self.actions(server, paused) {
            input.act(seat, action);
        }
        for answer in self.approvals.drain(..) {
            input.act(Seat(0), answer);
        }
        let seats = seats_of(server);
        self.asks_now |= seats != self.asks.seats;
        let mut asks = (*self.asks).clone();
        asks.interest = tick.is_multiple_of(INTEREST_EVERY) || std::mem::take(&mut self.asks_now);
        if asks.seats != seats {
            self.note_seats(tick, &asks.seats, &seats);
            asks.seats = seats;
            self.asks = Arc::new(asks.clone());
        }
        asks.copy = self
            .keeper
            .as_ref()
            .is_some_and(|keeper| keeper.wants(tick));
        let msec = self.rate.msec(tick);
        self.tick = tick;
        self.queued.push_back((tick, msec, input.clone()));
        (self.stepper).queue_step_viewed(
            tick,
            input,
            msec,
            StepReason::Authority,
            Some(Arc::new(asks)),
        );
    }

    /// Players came or left, so the universe is saved soon.
    fn note_seats(&mut self, tick: u64, before: &[Seat], now: &[Seat]) {
        let Some(keeper) = &mut self.keeper else {
            return;
        };
        let new = (now.iter().filter(|seat| !before.contains(seat))).map(|seat| (seat, "joined"));
        let gone = (before.iter().filter(|seat| !now.contains(seat))).map(|seat| (seat, "left"));
        for (seat, what) in new.chain(gone) {
            keeper.note(Reason {
                tick,
                seat: Some(*seat),
                ..Reason::of_server(format!("player.{what}"))
            });
        }
    }

    /// Whether the universe takes a tick now, apart from the clock.
    fn goes(&mut self, now: NetTime, server: &mut Server) -> bool {
        match self.state {
            State::Over => false,
            // One tick is taken for an action that a break lets through. The
            // clients see what it changed with the hold after it.
            State::Paused(_) => {
                let goes = (server.waiting().iter())
                    .any(|(seat, action)| *action == Action::Resume || self.passes(*seat, action));
                if goes {
                    server.release(now);
                }
                goes
            }
            State::Running if server.can_step(now) => true,
            State::Running => {
                self.clock = None;
                false
            }
        }
    }

    /// The players' actions for the next tick. While `paused` holds the game,
    /// the others wait until somebody resumes it.
    fn actions(&mut self, server: &mut Server, paused: Option<Seat>) -> Vec<(Seat, Action)> {
        let mut actions = std::mem::take(&mut self.after_break);
        actions.extend(server.actions());
        let ends = paused.is_none() || sim::party::take_calls(paused, &actions).is_none();
        if ends {
            return actions;
        }
        let (now, mut later): (Vec<_>, Vec<_>) =
            (actions.into_iter()).partition(|(seat, action)| self.passes(*seat, action));
        // Each action that passes takes the waiting ones out of the server, so
        // the server's limit does not hold for a whole break.
        let mut waiting: BTreeMap<Seat, usize> = BTreeMap::new();
        later.retain(|(seat, action)| {
            let own = matches!(action, Action::CellReady { .. });
            let count = waiting.entry(*seat).or_default();
            *count += usize::from(!own);
            own || *count <= MAX_WAITING_ACTIONS
        });
        self.after_break = later;
        now
    }

    /// Whether an action is taken while somebody holds the game. The server
    /// names the cell of an action around it.
    fn passes(&self, seat: Seat, action: &Action) -> bool {
        match action {
            Action::InCell { action, .. } => self.cells.passes_break(seat, action),
            action => self.cells.passes_break(seat, action),
        }
    }

    // -----------------------------------------------------------------
    // After a tick.

    fn land(
        &mut self,
        now: NetTime,
        server: &mut Server,
        stepped: Vec<UniverseStepped>,
    ) -> Vec<Landed> {
        let mut landed = Vec::with_capacity(stepped.len());
        for mut stepped in stepped {
            let Some((tick, msec, input)) = self.queued.pop_front() else {
                continue;
            };
            self.approvals.append(&mut stepped.approvals);
            let mut frames = BTreeMap::new();
            if let Some(view) = stepped.view.take() {
                let step = &stepped.step;
                let moment = Moment {
                    tick: step.tick,
                    time_ms: step.time_ms,
                    primary: step.primary_cell,
                    snapshots: &step.snapshots,
                    crossings: &step.crossings,
                };
                frames = self.tell(now, server, &input, &moment, *view);
            }
            landed.push(Landed {
                tick,
                msec,
                input,
                stepped,
                frames,
            });
        }
        for (cell, error) in self.stepper.take_errors() {
            self.cells.failed(cell, &error);
            self.events.push_back(HostEvent::Failed { cell, error });
        }
        if !self.stepper.has_universe() {
            self.state = State::Over;
            self.queued.clear();
        }
        landed
    }

    /// Passes a step to the server, and does what follows from it. Returns where
    /// the cells are.
    fn tell(
        &mut self,
        now: NetTime,
        server: &mut Server,
        input: &TickInput,
        moment: &Moment<'_>,
        view: UniverseView,
    ) -> BTreeMap<CellId, CellFrame> {
        if let Some(keeper) = &mut self.keeper {
            keeper.hear(&view.events);
            if let Some(copy) = view.copy {
                keeper.keep(*copy, guests_of(server));
            }
        }
        self.active = moment.snapshots.keys().copied().collect();
        self.living = view.living;
        self.over_areas = view.over_areas;
        self.held = view.held;
        if let Some(interest) = &view.interest {
            self.need(server, interest);
        }
        self.tell_notices(server, moment.tick, view.notices);
        let told = CellsStep {
            tick: moment.tick,
            time_ms: moment.time_ms,
            primary: moment.primary,
            snapshots: moment.snapshots,
            frames: &view.frames,
            portals: &view.portals,
            crossings: moment.crossings,
            gates: &view.gates,
        };
        server.stepped_universe(now, input, told);
        if let Some(interest) = &view.interest {
            server.set_interest(now, interest);
        }
        self.note_leaving(server, view.leaving);
        self.note_break(now, server, view.paused_by);
        if !view.wanted_sites.is_empty() {
            self.cells.sites_wanted(&view.wanted_sites);
        }
        self.change_cells(server, moment.tick);
        view.frames
    }

    /// Notes the cells of the players, and describes them to the server.
    fn need(&mut self, server: &mut Server, interest: &[SeatInterest]) {
        self.needed.clear();
        for seat in interest {
            for (at, cell) in seat.cells.iter().enumerate() {
                let used = self.needed.entry(cell.cell).or_default();
                used.occupied |= at == 0;
                used.waited_for |= cell.waited_for;
            }
        }
        for cell in self.needed.keys() {
            if self.described.contains(cell) {
                continue;
            }
            let about = match self.over_areas.contains(cell) {
                true => Some(open_space()),
                false => (self.cells).about(*self.living.get(cell).unwrap_or(cell)),
            };
            if let Some(about) = about {
                self.described.insert(*cell);
                server.describe_cell(*cell, about);
            }
        }
    }

    /// Tells the players what they see and hear at once.
    fn tell_notices(
        &mut self,
        server: &mut Server,
        tick: u64,
        notices: Vec<(CellId, Seat, Notice)>,
    ) {
        for (cell, seat, notice) in notices {
            let message = match notice {
                Notice::Show(screen) => Message::Screen(screen),
                Notice::Sound(sound) => Message::Sound(sound),
                Notice::Explosion(explosion) => Message::Explosion(explosion),
                Notice::Mod(notice) => Message::ModNotices {
                    tick,
                    epoch: server.epoch(),
                    notices: vec![notice],
                },
                notice => {
                    (self.events).push_back(HostEvent::Notice { seat, cell, notice });
                    continue;
                }
            };
            server.tell_in_cell(seat, cell, message);
        }
    }

    /// A script starts a new module.
    fn note_leaving(&mut self, server: &Server, leaving: Vec<Leaving>) {
        for left in &leaving {
            if self.refused.contains(left) {
                continue;
            }
            let module = left.module.clone();
            match server.can_move(&left.movers) {
                Ok(()) => {
                    self.state = State::Over;
                    self.events.push_back(HostEvent::NewModule {
                        module,
                        waypoint: left.waypoint.clone(),
                    });
                    break;
                }
                Err(why) => (self.events).push_back(HostEvent::Refused { module, why }),
            }
        }
        self.refused = leaving;
    }

    /// Holds the players' worlds while somebody pauses the game.
    fn note_break(&mut self, now: NetTime, server: &mut Server, paused_by: Option<Seat>) {
        match (self.state, paused_by) {
            (State::Over, _) => {}
            (_, Some(by)) => {
                self.state = State::Paused(by);
                self.clock = None;
                server.hold();
            }
            (State::Paused(_), None) => {
                self.state = State::Running;
                server.release(now);
            }
            (State::Running, None) => {}
        }
    }

    /// Lets the game say which cells change before the next tick.
    fn change_cells(&mut self, server: &Server, tick: u64) {
        let mut used = self.needed.clone();
        // Somebody who lost the connection finds the character where it was, so its cell
        // goes on running.
        for cell in server.cells_in_use().into_iter().chain(self.held.clone()) {
            used.entry(cell).or_default();
        }
        // The universe itself runs the others.
        used.retain(|cell, _| !self.living.contains_key(cell));
        let mut active = self.active.clone();
        active.retain(|cell| !self.living.contains_key(cell));
        for change in self.cells.choose(tick, &used, &active) {
            match change {
                CellChange::Activate(new) => {
                    let NewCell {
                        cell,
                        frame,
                        level,
                        config,
                        digest,
                    } = *new;
                    (self.stepper).queue_activate_cell(cell, frame, level, config, digest);
                }
                CellChange::Store(cell) if !used.contains_key(&cell) => {
                    self.stepper.queue_demote_cell(cell);
                }
                CellChange::Store(_) => {}
                CellChange::MoveOrigin { cell, steps } => {
                    self.stepper.queue_rebase_frame(cell, steps);
                }
            }
        }
    }
}

/// What players are told of a cell in space above an area. Their computers know the vehicles
/// and the star systems already.
fn open_space() -> CellAbout {
    CellAbout {
        place: CellPlace::Space {
            system: String::new(),
            sector: [0; 3],
        },
        level: None,
    }
}

/// Everybody whose seat is kept when the server starts again.
fn guests_of(server: &Server) -> Vec<Guest> {
    let tokens = server.tokens().into_iter();
    tokens.map(|(seat, token)| Guest { seat, token }).collect()
}

/// The seats with a player, by rising number.
fn seats_of(server: &Server) -> Vec<Seat> {
    let seats = (0..server.seats()).map(Seat);
    seats.filter(|seat| server.occupied(*seat)).collect()
}
