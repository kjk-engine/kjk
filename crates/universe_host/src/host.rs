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
use net::session::server::{CellAbout, CellsStep, GroupMove, Server, limit_waiting};
use sim::action::{Action, HostOrder};
use sim::interest::{AddedInterest, SeatInterest, Why};
use sim::notice::Notice;
use sim::{
    CellFrame, CellId, CrossingEntry, DeferredModEvent, InternId, Level, NewCharacter, Seat, SimId,
    Snapshot, StepReason, TickInput, TickRate, Universe, WorldConfig,
};

use crate::keeper::{Keeper, Kept};
use crate::stepper::{Failure, ForInside, Tried, UniverseSlot, UniverseStepped, UniverseStepper};
use crate::storage::{Guest, Players, Reason};
use crate::view::{Asks, Leaving, UniverseView, Viewer};

mod harbour;

use harbour::Harbour;
pub use harbour::Passage;

/// The cells of the players are read once in so many ticks.
const INTEREST_EVERY: u64 = 8;
/// So many ticks a game that the caller holds goes on after an action. The code of a mod hears of
/// the action in the first tick, and of what came of its own answer a little later.
const ANSWER_TICKS: u64 = 4;
/// A host that is this far behind its clock does not catch up. It goes on from
/// the time that it is.
const MAX_BEHIND_US: u64 = 200_000;
/// When a new player could not get a character, the host tries again after so many ticks.
const WELCOMES_EVERY: u64 = 125;
/// A host that follows the clock of its server is faster or slower by one part in so many.
/// The players do not notice that.
const FOLLOWS_BY: u64 = 50;

/// A cell that players have or need.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Used {
    /// The character of a seat is there. It stays there when its player loses
    /// the connection, and the simulation refuses to store the cell.
    pub occupied: bool,
    /// The character of a player waits for it (`CellInterest::waited_for`).
    pub waited_for: bool,
    /// A player's craft is there, or a player sees it through a window.
    pub seen: bool,
}

impl Used {
    /// Whether players are sent the cell only because an open doorway to it is
    /// near, or was. Such a cell can be stored when a character waits for
    /// another one.
    pub fn is_only_near(self) -> bool {
        self == Used::default()
    }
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
    /// The cell is stored. The host does not do it while a player uses the cell,
    /// unless the cell is only near (`Used::is_only_near`).
    Store(CellId),
    /// The origin of the cell moves by so many steps (`Universe::rebase_frame`).
    MoveOrigin {
        cell: CellId,
        steps: [i32; 3],
    },
}

/// What a game has for the inside of a ship that comes from another universe
/// ([`Cells::level_of`]).
pub enum InsideLevel {
    Ready(Box<ForInside>),
    /// The game still loads it.
    Loads,
    /// The game does not have it, or cannot load it.
    Missing,
}

/// The cells of a game: what they are, and when they run.
pub trait Cells: Send {
    /// The host starts with `universe`. A saved one can have cells that the game made while it
    /// ran before.
    fn begins(&mut self, universe: &Universe) {
        let _ = universe;
    }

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

    /// Ships fly down to these areas. Each is a record of the kind `site` with the name of its
    /// area. The game loads them when it can. A ship waits above an area until then. This is said
    /// before each `choose` as long as such a ship is there. The answer is the areas that the game
    /// cannot load. The crews of the ships are told, and the universe asks for these areas no
    /// more.
    fn sites_wanted(&mut self, sites: &[(InternId, String)]) -> Vec<String> {
        let _ = sites;
        Vec::new()
    }

    /// Players wait for these modules, which are no active cells. The game loads them. This is
    /// said before each `choose` as long as somebody waits. The answer is the modules that the
    /// game cannot load. Their players stay where they are.
    fn modules_wanted(&mut self, modules: &[String]) -> Vec<String> {
        modules.to_vec()
    }

    /// Tells the game how many active cells the universe itself runs right now
    /// (`Universe::living_cells`) and the universe's active-cell limit
    /// (`UniverseMode::max_active_cells`). Those cells occupy slots against `max_active` and
    /// cannot be stored by the game. A room inside of a ship that nobody is in does not count,
    /// because it gives up its place (`Universe::activate_cell`). This is said before each
    /// `choose`.
    fn active_budget(&mut self, living: usize, max_active: usize) {
        let _ = (living, max_active);
    }

    /// The level of the module `module`, which is the inside of a ship that comes from
    /// another universe of the server, or that will come soon. As long as the game loads it, the
    /// host asks again. It turns the ship down when the game does not have the module, and also
    /// when the module does not load for some seconds.
    fn level_of(&mut self, _module: &str) -> InsideLevel {
        InsideLevel::Missing
    }

    /// A ship came from another universe, and the cell of `frame` is its inside, which has
    /// the module `module`. The cell runs already.
    fn ship_came(&mut self, _frame: CellFrame, _module: &str) {}

    /// The ship whose inside was `cell` left for another universe. The cell is gone.
    fn ship_left(&mut self, _cell: CellId) {}

    /// Where the character of a new player begins, and what it is. This is asked again after
    /// each tick until there is an answer, for example because the cell does not run yet. In a
    /// game whose characters are all there from the beginning there is none. A character
    /// without a name gets the name with which the player joined.
    fn new_character(&mut self, _seat: Seat, _active: &BTreeSet<CellId>) -> Option<NewCharacter> {
        None
    }

    /// `cell` could not become active.
    fn failed(&mut self, cell: CellId, error: &str);

    /// The cells that the game could not load since the last call, and why. The host says them
    /// ([`HostEvent::Failed`]). A game that says them by itself has nothing to do here.
    fn troubles(&mut self) -> Vec<(CellId, String)> {
        Vec::new()
    }

    /// `cell` was not stored, although `choose` asked for it. It still runs, and
    /// `choose` can ask for it again. A game that keeps no account of the cells
    /// that it stores has nothing to do here.
    fn not_stored(&mut self, _cell: CellId, _error: &str) {}

    /// Whether `cell` cannot run, because as many cells run as may, and none of
    /// them can be stored for it. A game without such a limit always has room.
    fn has_no_room(&self, _cell: CellId) -> bool {
        false
    }

    /// Whether an action of a player is taken while somebody holds the game. A
    /// game with mods also lets through the actions of its mods that may.
    fn passes_break(&self, seat: Seat, action: &Action) -> bool {
        sim::party::passes_break(seat, action)
    }
}

/// What the caller has to know.
#[derive(Debug)]
pub enum HostEvent {
    /// A cell did not become active, or was not stored, or its origin did not
    /// move. A cell that was not stored still runs. If a step panicked, the
    /// error is for the root cell, and the universe takes no more ticks. The
    /// caller then stops this host.
    Failed { cell: CellId, error: String },
    /// A script starts a new module for all players. The universe stands still.
    /// The caller stops this host (`UniverseHost::stop`) and installs the module.
    NewModule { module: String, waypoint: String },
    /// A script wanted to start a new module for some of the players. They stay
    /// where they are, and everybody plays on. The request is gone, so the
    /// script has to ask again.
    Refused { module: String, why: GroupMove },
    /// The players in `seats` wanted to go to `module`, and the game cannot load it. They stay
    /// where they are, and everybody plays on. There are no such players when only a ship needs
    /// the module for its inside.
    NoModule { module: String, seats: Vec<Seat> },
    /// The character of `seat` waits for `cell`, which cannot run.
    /// Every cell that runs has a character in it, or a player sees it, or a
    /// character waits for it too. The character goes on when one of them is
    /// stored.
    NoRoom { seat: Seat, cell: CellId },
    /// Something to tell a player in words, which only the game has.
    Notice {
        seat: Seat,
        cell: CellId,
        notice: Notice,
    },
    /// What became of a copy for the database ([`UniverseHost::save_with`]). When another
    /// process has the universe, it takes no more ticks, and the caller stops this host.
    Kept(Kept),
    /// A ship left for another universe of the server, or came from one
    /// ([`UniverseHost::sail_with`]).
    Ship { ship: SimId, what: Passage },
    /// The universe `to` has the ship with these players, by their seats here. They were sent
    /// to its server.
    Handed { to: u16, players: Vec<Seat> },
    /// The disk with the ships on their way does not work. The host tries again.
    NoStore { error: String },
    /// Every seat had a player or was kept for one. The seat of the player who has been away the
    /// longest is open now. The next new player gets it with the character in it. A player who
    /// arrives with a ship gets it without this character.
    SeatOpened { seat: Seat },
}

/// A finished tick, for a recording, for measurements and for the program of a project.
pub struct Landed {
    pub tick: u64,
    pub msec: u32,
    pub input: TickInput,
    /// Its snapshots have every cell that ran, as the cell was after the tick.
    pub stepped: UniverseStepped,
    /// Everything that happened in the tick, in the order in which it happened and before any limit
    /// of the mods. There is nothing before [`UniverseHost::save_with`], because the universe keeps no events until then.
    pub events: Vec<DeferredModEvent>,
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
    /// When the host was last told the tick of its server (`follow`).
    followed: Option<NetTime>,
    /// What the ticks that the worker has not finished were queued with.
    queued: VecDeque<(u64, u32, TickInput)>,
    /// What waits until a break ends.
    after_break: Vec<(Seat, Action)>,
    /// What the project says about trades of mods, for the next tick.
    approvals: Vec<Action>,
    /// What the program of a project changes ([`Self::order`]).
    orders: Vec<Action>,
    /// The connection of each player (`Server::connection_in`) when the actions
    /// were read last.
    players: BTreeMap<Seat, u64>,
    /// The connection of each player who had a character or was given one. Such a player
    /// gets no other one, also when a ship took the character to another universe.
    settled: BTreeMap<Seat, u64>,
    /// The tick from which the host asks for a character again after a failure.
    welcomes_from: u64,
    asks: Arc<Asks>,
    /// The cells of the players are read after the next tick in any case.
    asks_now: bool,
    /// The cells of the players in the last interest.
    needed: BTreeMap<CellId, Used>,
    /// The players whose characters wait for a cell in the last interest, each
    /// with that cell. And those of them whose cell has no room.
    waits: BTreeSet<(Seat, CellId)>,
    no_room: BTreeSet<(Seat, CellId)>,
    /// The cells that the server knows.
    described: BTreeSet<CellId>,
    active: BTreeSet<CellId>,
    /// The universe's `max_active_cells` limit (`UniverseMode::max_active_cells`).
    max_active: usize,
    /// The active cells that the universe itself makes and stores, each with the
    /// cell of the game that it is like.
    living: BTreeMap<CellId, CellId>,
    /// Those of them that are like an area but are open space.
    over_areas: BTreeSet<CellId>,
    /// Those of them that are the room inside of a ship, each with the ship's record.
    rooms: BTreeMap<CellId, InternId>,
    /// The stored rooms, each with the record of the ship and the cell that it is like.
    stored_rooms: BTreeMap<CellId, (InternId, CellId)>,
    /// The stored cells that are not in open space.
    stored_areas: BTreeSet<CellId>,
    /// No module starts ([`Self::stay`]).
    stays: bool,
    /// The seats of the players who have a character are kept for good
    /// ([`Self::keeping_seats`]).
    keeps_seats: bool,
    /// The caller holds the game ([`Self::hold`]).
    is_held: bool,
    /// The last tick that the universe takes although the caller holds the game.
    answers_until: u64,
    /// The modules that were refused after the last tick.
    refused: Vec<(String, GroupMove)>,
    events: VecDeque<HostEvent>,
    keeper: Option<Keeper>,
    harbour: Option<Harbour>,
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
        mut cells: Box<dyn Cells>,
        added: AddedInterest,
    ) -> UniverseHost {
        universe.set_portals_wait(true);
        cells.begins(&universe);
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
        server.set_by_sensors(added.by_sensors);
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
        let max_active = usize::from(universe.mode().max_active_cells());
        let mut host = UniverseHost {
            slot: UniverseSlot::new(universe, levels),
            stepper: UniverseStepper::new(),
            cells,
            rate: TickRate::default(),
            state: State::Running,
            tick: moment.tick,
            clock: None,
            followed: None,
            queued: VecDeque::new(),
            after_break: Vec::new(),
            approvals: Vec::new(),
            orders: Vec::new(),
            players: BTreeMap::new(),
            settled: BTreeMap::new(),
            welcomes_from: 0,
            asks,
            asks_now: false,
            needed: BTreeMap::new(),
            waits: BTreeSet::new(),
            stored_areas: BTreeSet::new(),
            no_room: BTreeSet::new(),
            described: BTreeSet::new(),
            active: BTreeSet::new(),
            max_active,
            living: BTreeMap::new(),
            over_areas: BTreeSet::new(),
            rooms: BTreeMap::new(),
            stored_rooms: BTreeMap::new(),
            stays: false,
            keeps_seats: false,
            is_held: false,
            answers_until: 0,
            refused: Vec::new(),
            events: VecDeque::new(),
            keeper: None,
            harbour: None,
        };
        host.stepper.check_in(&mut host.slot);
        if server.newest_tick() < Some(moment.tick) {
            host.tell(now, server, &TickInput::default(), &moment, view);
        } else {
            // The players begin in their cells with the next tick, and the server has to know by
            // then what these cells are.
            let interest = view.interest.as_deref().unwrap_or(&[]);
            host.active = ids.into_iter().collect();
            (host.living, host.over_areas) = (view.living, view.over_areas);
            host.rooms = view.rooms;
            host.need(server, interest, &view.inhabited);
        }
        host
    }

    /// The players stay in this universe. A script that starts a new module is refused
    /// ([`HostEvent::Refused`]), also when all players would go.
    #[must_use]
    pub fn stay(mut self) -> Self {
        self.stays = true;
        self
    }

    /// With `keeps` the seat of a guest who has a character is kept for good
    /// (`Server::keep_for_good`), because the character belongs to that player. The first seat
    /// belongs to the player who hosts and is not kept. On a server without a host
    /// (`Server::without_host`) all seats are kept. When none is open there any more, the seat of
    /// the player who has been away the longest opens, so new players can still join
    /// ([`HostEvent::SeatOpened`]).
    #[must_use]
    pub fn keeping_seats(mut self, keeps: bool) -> Self {
        self.keeps_seats = keeps;
        self
    }

    /// Holds the game or lets it go on, for example while a menu is open in a game that one
    /// person plays alone. The world stands still for all players. The universe still takes a few
    /// ticks after each action that a player sends, so what the player does in the menu happens.
    pub fn hold(&mut self, now: NetTime, server: &mut Server, holds: bool) {
        if self.is_held == holds {
            return;
        }
        self.is_held = holds;
        if self.state != State::Running {
            return;
        }
        self.clock = None;
        match holds {
            // A tick on its way is still told to the players, and the hold comes after it.
            true if self.stepper.in_flight() > 0 => {}
            true => server.hold(),
            false => server.release(now),
        }
    }

    /// Whether the universe takes a few ticks for an action although the caller holds the game.
    pub fn answers(&self) -> bool {
        self.is_held && self.tick < self.answers_until
    }

    /// The last tick that was queued.
    pub fn tick(&self) -> u64 {
        self.tick
    }

    /// Whether the universe takes no more ticks. The caller then stops this host.
    pub fn is_over(&self) -> bool {
        self.state == State::Over
    }

    /// The cells that ran in the last finished tick.
    pub fn active(&self) -> &BTreeSet<CellId> {
        &self.active
    }

    /// The rooms inside of ships in flight, with the record of the ship. They ran in the last
    /// finished tick as well.
    pub fn rooms(&self) -> &BTreeMap<CellId, InternId> {
        &self.rooms
    }

    /// How many actions wait until a break ends.
    pub fn waiting(&self) -> usize {
        self.after_break.len()
    }

    /// What the host adds to the interest of its players.
    pub fn added_interest(&self) -> AddedInterest {
        AddedInterest::clone(&self.asks.added)
    }

    /// Changes what the host adds to the interest of its players.
    pub fn add_interest(&mut self, server: &mut Server, added: AddedInterest) {
        server.set_by_sensors(added.by_sensors);
        server.set_hidden(added.hidden.clone());
        Arc::make_mut(&mut self.asks).added = Arc::new(added);
        self.asks_now = true;
    }

    /// Changes something in the world with the next tick that begins. A recording has the order,
    /// so a replay does the same. An order about a character or a ship finds the cell by itself,
    /// and `cell` is for a new ship. When it cannot be carried out, the event `change.refused`
    /// says why. The orders wait while a player holds the game.
    pub fn order(&mut self, cell: Option<CellId>, order: HostOrder) {
        let action = Action::Host(Box::new(order));
        self.orders.push(match cell {
            Some(cell) => action.in_cell(cell),
            None => action,
        });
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
        let mut landed = Vec::new();
        if !self.settle(now, server, &mut landed) {
            self.note_kept(Kept::Failed {
                tick: self.tick,
                why: "a ship on its way could not be stored".to_string(),
            });
            return landed;
        }
        let (copy, more) = self.with_universe(now, server, Universe::checkpoint);
        landed.extend(more);
        if let (Some(keeper), Some(copy)) = (&mut self.keeper, copy) {
            let mut kept = Vec::from_iter(keeper.wait());
            if !kept.contains(&Kept::Superseded) {
                keeper.keep(copy, players_of(server, self.harbour.as_ref()));
                kept.extend(keeper.wait());
            }
            kept.into_iter().for_each(|kept| self.note_kept(kept));
        }
        landed
    }

    fn note_kept(&mut self, kept: Kept) {
        match &kept {
            // The other process has the ships on their way too.
            Kept::Superseded => {
                self.state = State::Over;
                self.harbour = None;
            }
            Kept::Written(entry) => {
                if let Some(harbour) = &self.harbour {
                    harbour.saved(entry.handoffs.clone());
                }
            }
            Kept::Failed { .. } => {}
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
        self.meet_ships(now, server);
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
        let mut landed = Vec::new();
        self.settle(now, server, &mut landed);
        self.stepper.check_out(&mut self.slot);
        let done = self.slot.universe_mut().map(act);
        if done.is_some() {
            self.stepper.check_in(&mut self.slot);
        }
        (done, landed)
    }

    /// Ends the loop. The universe is as it was after the last tick.
    pub fn stop(mut self, now: NetTime, server: &mut Server) -> (UniverseSlot, Vec<Landed>) {
        let mut landed = Vec::new();
        self.settle(now, server, &mut landed);
        let stepped = self.stepper.check_out(&mut self.slot);
        landed.extend(self.land(now, server, stepped));
        (self.slot, landed)
    }

    /// When the next tick is due. None while the universe stands still.
    pub fn next_due(&self) -> Option<NetTime> {
        let (from, at) = self.clock?;
        let since = self.rate.time_ms(self.tick + 1) - self.rate.time_ms(from);
        (self.state == State::Running).then(|| at.plus(since * 1_000))
    }

    /// The server with all of its universes has come to `tick` at `now`. The universe comes
    /// nearer to that a little with each call, by at most 2% of the time since the last call.
    /// A universe cannot take in a ship that left at a later tick than its own.
    ///
    /// A universe that was loaded and is far behind is put on before the host starts
    /// (`Universe::catch_up`).
    pub fn follow(&mut self, now: NetTime, tick: u64) {
        let since = self.followed.replace(now).map_or(0, |last| now.since(last));
        let most = since / FOLLOWS_BY;
        let Some(due) = self.next_due() else {
            return;
        };
        let own = self.rate.time_ms(self.tick + 1) * 1_000;
        let common = self.rate.time_ms(tick) * 1_000;
        let wanted = match own >= common {
            true => now.0.saturating_add(own - common),
            false => now.0.saturating_sub(common - own),
        };
        // The clock begins again at the next tick. Its old beginning can be so near to 0 that
        // it cannot be put back.
        let due = match wanted >= due.0 {
            true => due.0 + (wanted - due.0).min(most),
            false => due.0.saturating_sub((due.0 - wanted).min(most)),
        };
        self.clock = Some((self.tick + 1, NetTime(due)));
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
        if paused.is_none() {
            for order in self.orders.drain(..) {
                input.act(Seat(0), order);
            }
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
            .is_some_and(|keeper| keeper.wants(tick) && !self.is_unsettled());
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
            State::Running if self.is_held => {
                if !server.waiting().is_empty() {
                    self.answers_until = self.tick + ANSWER_TICKS;
                }
                if self.tick >= self.answers_until {
                    return false;
                }
                server.release(now);
                server.can_step(now)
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
        self.forget_who_left(server);
        let mut actions = std::mem::take(&mut self.after_break);
        actions.extend(server.actions());
        let ends = paused.is_none() || sim::party::take_calls(paused, &actions).is_none();
        if ends {
            return actions;
        }
        let (now, mut later): (Vec<_>, Vec<_>) =
            (actions.into_iter()).partition(|(seat, action)| self.passes(*seat, action));
        limit_waiting(&mut later);
        self.after_break = later;
        now
    }

    /// Drops what waits of the players who are gone, because the next player in
    /// the seat did not ask for it. The host's own word on the cells stays.
    fn forget_who_left(&mut self, server: &Server) {
        let seats = (0..server.seats()).map(Seat);
        let players = seats.filter_map(|seat| Some((seat, server.connection_in(seat)?)));
        let before = std::mem::replace(&mut self.players, players.collect());
        self.after_break.retain(|(seat, action)| {
            matches!(action, Action::CellReady { .. }) || before.get(seat) == self.players.get(seat)
        });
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
            let (mut frames, mut events) = (BTreeMap::new(), Vec::new());
            if let Some(mut view) = stepped.view.take() {
                events = std::mem::take(&mut view.events);
                if let Some(keeper) = &mut self.keeper {
                    keeper.hear(&events);
                }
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
                events,
                frames,
            });
        }
        for Failure { cell, tried, error } in self.stepper.take_errors() {
            match tried {
                Tried::Activate => self.cells.failed(cell, &error),
                Tried::Store => self.cells.not_stored(cell, &error),
                Tried::AddCharacter(seat) => {
                    self.settled.remove(&seat);
                    self.welcomes_from = self.tick + WELCOMES_EVERY;
                }
                Tried::MoveOrigin | Tried::RefuseModule | Tried::Sail | Tried::Step => {}
            }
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
        if let (Some(keeper), Some(copy)) = (&mut self.keeper, view.copy) {
            keeper.keep(*copy, players_of(server, self.harbour.as_ref()));
        }
        self.active = moment.snapshots.keys().copied().collect();
        self.living = view.living;
        self.over_areas = view.over_areas;
        self.rooms = view.rooms;
        self.stored_rooms = view.stored_rooms;
        if let Some(interest) = &view.interest {
            self.need(server, interest, &view.inhabited);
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
            places: &view.places,
            ports: &view.ports,
        };
        server.stepped_universe(now, input, told);
        if let Some(interest) = &view.interest {
            server.set_interest(now, interest);
        }
        self.note_leaving(server, view.leaving);
        self.note_break(now, server, view.paused_by);
        let mut missing = BTreeSet::new();
        if !view.wanted_sites.is_empty() {
            missing.extend(self.cells.sites_wanted(&view.wanted_sites));
        }
        let mut wanted = view.wanted_modules;
        if let Some(harbour) = &self.harbour {
            // A ship that can still come back brings its area with it.
            wanted.retain(|module| !harbour.is_out(module));
        }
        if !wanted.is_empty() {
            missing.extend(self.cells.modules_wanted(&wanted));
        }
        for module in missing {
            (self.stepper).queue_refuse_named_module(module.clone());
            let waited = (view.waiting.iter())
                .filter(|(name, _)| name.eq_ignore_ascii_case(&module))
                .flat_map(|(_, seats)| seats.iter().copied());
            let seats = waited.collect();
            self.events.push_back(HostEvent::NoModule { module, seats });
        }
        self.change_cells(server, moment.tick);
        self.welcome(server, &view.without);
        if self.keeps_seats {
            let has_host = !server.has_no_host();
            let is_of_host = |seat: &Seat| has_host && *seat == Seat(0);
            let guests = view.seated.into_iter().filter(|seat| !is_of_host(seat));
            let guests = guests.collect();
            match &mut self.harbour {
                Some(harbour) => harbour.keep_guests(guests, server),
                None => server.keep_for_good(guests),
            }
            if !has_host {
                let opened = server.open_longest_kept(now, 1).into_iter();
                self.events
                    .extend(opened.map(|seat| HostEvent::SeatOpened { seat }));
            }
        }
        self.stored_areas = view.stored_areas;
        self.ask_for_areas(view.bound_areas);
        self.let_leave(now, &view.departing);
        view.frames
    }

    /// Gives characters to the new players. The seats `without` have a player and no
    /// character. A player whose seat was kept has a character here or on a ship that is on
    /// its way, and gets no other one.
    fn welcome(&mut self, server: &Server, without: &[Seat]) {
        if self.state != State::Running || self.tick < self.welcomes_from {
            return;
        }
        let seats = self.asks.seats.clone();
        for seat in seats {
            let connection = server.connection_in(seat);
            let Some(connection) = connection.filter(|_| server.is_new_in(seat)) else {
                continue;
            };
            if self.settled.get(&seat) == Some(&connection) {
                continue;
            }
            if without.contains(&seat) {
                let Some(mut new) = self.cells.new_character(seat, &self.active) else {
                    continue;
                };
                let nameless = (new.persona.as_mut()).filter(|persona| persona.name.is_empty());
                if let Some((persona, name)) = nameless.zip(server.name_in(seat)) {
                    persona.name = name.to_string();
                }
                self.stepper.queue_add_character(seat, new);
                self.asks_now = true;
            }
            self.settled.insert(seat, connection);
        }
    }

    /// Notes the cells of the players, and describes them to the server.
    /// `inhabited` are the cells with the character of a seat.
    fn need(
        &mut self,
        server: &mut Server,
        interest: &[SeatInterest],
        inhabited: &BTreeSet<CellId>,
    ) {
        self.needed.clear();
        self.waits.clear();
        for cell in inhabited {
            self.needed.entry(*cell).or_default().occupied = true;
        }
        for seat in interest {
            for cell in &seat.cells {
                let used = self.needed.entry(cell.cell).or_default();
                used.waited_for |= cell.waited_for;
                used.seen |= cell.why != Why::Portal;
                let waits = cell.waited_for.then_some((seat.seat, cell.cell));
                self.waits.extend(waits);
            }
        }
        for cell in self.needed.keys() {
            if self.described.contains(cell) {
                continue;
            }
            // The game does not know the number of a room, also not while the room is stored.
            let stored = self.stored_rooms.get(cell);
            let like = (self.living.get(cell)).or(stored.map(|(_, like)| like));
            let ship = (self.rooms.get(cell)).or(stored.map(|(ship, _)| ship));
            let about = (self.cells).about(*like.unwrap_or(cell));
            let about = match (ship, self.over_areas.contains(cell)) {
                (Some(ship), _) => Some(room(*ship, about)),
                (None, true) => Some(open_space(about)),
                (None, false) => about,
            };
            if let Some(about) = about {
                self.described.insert(*cell);
                server.describe_cell(*cell, about);
            }
        }
        // The universe gives each new cell a number of its own, so there are always more of them.
        // A cell that somebody needs again is described again.
        let (needed, active) = (&self.needed, &self.active);
        self.described.retain(|cell| {
            let keeps = needed.contains_key(cell) || active.contains(cell);
            if !keeps {
                server.forget_cell(*cell);
            }
            keeps
        });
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
        let before = std::mem::take(&mut self.refused);
        for left in leaving {
            let module = left.module;
            let can_move = match self.stays {
                true => Err(GroupMove {
                    movers: left.movers.clone(),
                    stay: Vec::new(),
                }),
                false => server.can_move(&left.movers),
            };
            let why = match can_move {
                Ok(()) => {
                    self.state = State::Over;
                    self.events.push_back(HostEvent::NewModule {
                        module,
                        waypoint: left.waypoint,
                    });
                    break;
                }
                Err(why) => why,
            };
            // Otherwise the players of the cell would be moved later, when
            // nobody expects it. A request for everybody waits for the players
            // who have no character yet, but not when nobody ever goes.
            match left.cell {
                Some(cell) => self.stepper.queue_refuse_module(cell),
                None if self.stays => self.stepper.queue_refuse_named_module(module.clone()),
                None => {}
            }
            let refused = (module, why);
            if !before.contains(&refused) {
                let (module, why) = refused.clone();
                self.events.push_back(HostEvent::Refused { module, why });
            }
            self.refused.push(refused);
        }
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
                match self.is_held {
                    true => server.hold(),
                    false => server.release(now),
                }
            }
            (State::Running, None) if self.is_held && self.tick >= self.answers_until => {
                self.clock = None;
                server.hold();
            }
            (State::Running, None) => {}
        }
    }

    /// Lets the game say which cells change before the next tick.
    fn change_cells(&mut self, server: &Server, tick: u64) {
        let mut used = self.needed.clone();
        for cell in server.cells_in_use() {
            used.entry(cell).or_default();
        }
        // The universe itself runs the others.
        used.retain(|cell, _| !self.living.contains_key(cell));
        let mut active = self.active.clone();
        active.retain(|cell| !self.living.contains_key(cell));
        let is_idle = |room: &&CellId| self.needed.get(room).is_none_or(|used| !used.occupied);
        let idle = self.rooms.keys().filter(is_idle).count();
        let living = self.active.len().saturating_sub(active.len() + idle);
        self.cells.active_budget(living, self.max_active);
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
                CellChange::Store(cell)
                    if used.get(&cell).is_none_or(|used| used.is_only_near()) =>
                {
                    self.stepper.queue_demote_cell(cell);
                }
                CellChange::Store(_) => {}
                CellChange::MoveOrigin { cell, steps } => {
                    self.stepper.queue_rebase_frame(cell, steps);
                }
            }
        }
        for (cell, error) in self.cells.troubles() {
            self.events.push_back(HostEvent::Failed { cell, error });
        }
        let full = |(_, cell): &&(Seat, CellId)| self.cells.has_no_room(*cell);
        let no_room: BTreeSet<_> = self.waits.iter().filter(full).copied().collect();
        for (seat, cell) in no_room.difference(&self.no_room).copied() {
            self.events.push_back(HostEvent::NoRoom { seat, cell });
        }
        self.no_room = no_room;
    }
}

/// What players are told of a cell in space above the area `area`. Their computers take the
/// vehicles and the star systems from that area.
fn open_space(area: Option<CellAbout>) -> CellAbout {
    CellAbout {
        place: CellPlace::Space {
            like: area.map(|area| Box::new(area.place)),
        },
        level: None,
    }
}

/// What players are told of the room inside of a ship with the record `ship`. Their
/// computers take the vehicles from the area that `like` is or that it is like.
fn room(ship: InternId, like: Option<CellAbout>) -> CellAbout {
    let area = like.and_then(|like| like.place.files().cloned());
    CellAbout {
        place: CellPlace::Inside {
            ship,
            like: area.map(Box::new),
        },
        level: None,
    }
}

/// Everybody whose seat is kept when the server starts again, and those who left with a ship.
/// Nobody is both. Who left has the old seat until the other server has the ship, but the
/// character in this seat can soon be that of somebody who comes with another ship.
fn players_of(server: &Server, harbour: Option<&Harbour>) -> Players {
    let gone = harbour.map_or_else(Vec::new, Harbour::gone);
    let keys = server.seat_keys().into_iter();
    let guests = keys
        .filter(|(_, key)| gone.iter().all(|one| one.key != *key))
        .map(|(seat, key)| Guest { seat, key })
        .collect();
    Players { guests, gone }
}

/// The seats with a player, by rising number.
fn seats_of(server: &Server) -> Vec<Seat> {
    let seats = (0..server.seats()).map(Seat);
    seats.filter(|seat| server.occupied(*seat)).collect()
}

#[cfg(feature = "probes")]
pub mod probes {
    use std::sync::Mutex;

    use net::handshake::Credentials;
    use net::link;
    use net::session::msg::LevelRequest;
    use net::session::server::ServerConfig;
    use net::wire::{ClientModsSummary, PeerTarget};

    use super::*;

    #[derive(Default)]
    struct BudgetReport {
        living: usize,
        max_active: usize,
        managed_active: BTreeSet<CellId>,
        used_cells: BTreeSet<CellId>,
        no_room: BTreeSet<CellId>,
    }

    struct BudgetSpy {
        report: Arc<Mutex<BudgetReport>>,
    }

    impl Cells for BudgetSpy {
        fn about(&mut self, _: CellId) -> Option<CellAbout> {
            None
        }

        fn active_budget(&mut self, living: usize, max_active: usize) {
            let mut report = self.report.lock().expect("lock");
            report.living = living;
            report.max_active = max_active;
        }

        fn choose(
            &mut self,
            _: u64,
            used: &BTreeMap<CellId, Used>,
            active: &BTreeSet<CellId>,
        ) -> Vec<CellChange> {
            let mut report = self.report.lock().expect("lock");
            report.managed_active = active.clone();
            report.used_cells = used.keys().copied().collect();
            report.no_room.clear();
            let occupied = active.len().saturating_add(report.living);
            if occupied >= report.max_active {
                for (cell, state) in used {
                    if state.waited_for && !active.contains(cell) {
                        report.no_room.insert(*cell);
                    }
                }
            }
            Vec::new()
        }

        fn failed(&mut self, _: CellId, _: &str) {}

        fn has_no_room(&self, cell: CellId) -> bool {
            self.report.lock().expect("lock").no_room.contains(&cell)
        }
    }

    fn test_server() -> Server {
        let config = ServerConfig {
            seats: 1,
            rate: TickRate::default(),
            every: 2,
            link: link::Config::default(),
            load_wait_us: 1_000_000,
            secret: [1; 32],
            join_key: None,
            credentials: Credentials {
                build: "test".to_string(),
                rules_edition: 0,
                combat_modes: Vec::new(),
                sync_capable: false,
                games: Vec::new(),
                name: "host".to_string(),
                reconnect: None,
                client_mods: ClientModsSummary::default(),
                target: PeerTarget::default(),
            },
            stances: Vec::new(),
            collision: 1,
            quorum_percent: 100,
        };
        Server::new(config, LevelRequest::Stage(Level::arena().id()))
    }

    /// A universe gives each new cell a number of its own. A host that runs for weeks keeps the
    /// descriptions of those cells only that somebody needs.
    pub fn a_host_forgets_the_cells_that_nobody_needs() {
        let (id, level) = (CellId(0), Level::arena());
        let universe =
            Universe::new_multi_cell(2, id, CellFrame::root(id), WorldConfig::one_seat(), level)
                .expect("universe");
        let mut server = test_server();
        let cells = Box::new(BudgetSpy {
            report: Arc::default(),
        });
        let added = AddedInterest::default();
        let mut host = UniverseHost::start(NetTime(0), &mut server, universe, cells, added);
        for nth in 0..100 {
            let room = CellId(1_000 + nth);
            host.rooms = BTreeMap::from([(room, InternId::of("kjk.vehicles:craft/ebon_hawk"))]);
            for _ in 0..2 {
                host.need(&mut server, &[], &BTreeSet::from([room]));
                assert_eq!(host.described, BTreeSet::from([room]));
            }
        }
        let _ = host.stop(NetTime(1), &mut server);
    }

    /// A host that is behind the clock of its server, or ahead of it, comes to it.
    pub fn a_host_follows_the_clock_of_its_server() {
        for (begins, name) in [(1_000, "behind"), (0, "ahead")] {
            let level = Level::arena();
            let mut universe = Universe::new_multi_cell(
                2,
                CellId(0),
                CellFrame::root(CellId(0)),
                WorldConfig::one_seat(),
                level,
            )
            .expect("universe");
            // The common clock is at 1,000 ms at the beginning. The one is 60 ticks behind
            // it, and the other one 60 ticks ahead.
            universe.catch_up(if begins == 0 { 185 } else { 65 }, 0);
            let mut server = test_server();
            let cells = Box::new(BudgetSpy {
                report: Arc::default(),
            });
            let added = AddedInterest::default();
            let mut host = UniverseHost::start(NetTime(0), &mut server, universe, cells, added);
            host.tick = if begins == 0 { 185 } else { 65 };
            let mut before = host.tick;
            let mut most = 0;
            for turn in 0..30_000_u64 {
                let now = NetTime(turn * 1_000);
                host.follow(now, 125 + turn / 8);
                host.turn(now, &mut server);
                host.wait(now, &mut server);
                assert!(host.tick - before <= 1, "{name}: a tick is missing");
                before = host.tick;
                if turn > 28_000 {
                    most = most.max(host.tick.abs_diff(125 + turn / 8));
                }
            }
            assert!(most <= 1, "{name}: {most} ticks off");
            let _ = host.stop(NetTime(1), &mut server);
        }
    }

    pub fn change_cells_reports_living_occupancy_against_max_active() {
        let level = Level::arena();
        let universe = Universe::new_multi_cell(
            3,
            CellId(0),
            CellFrame::root(CellId(0)),
            WorldConfig::one_seat(),
            level,
        )
        .expect("universe");
        let mut server = test_server();
        let report = Arc::new(Mutex::new(BudgetReport::default()));
        let cells = Box::new(BudgetSpy {
            report: Arc::clone(&report),
        });
        let mut host = UniverseHost::start(
            NetTime(0),
            &mut server,
            universe,
            cells,
            AddedInterest::default(),
        );

        // Two living space cells plus Cell(0) fill all 3 active-cell slots.
        let living_a = CellId(100);
        let living_b = CellId(101);
        let wanted = CellId(1);
        host.active = BTreeSet::from([CellId(0), living_a, living_b]);
        host.living = BTreeMap::from([(living_a, CellId(0)), (living_b, CellId(0))]);
        host.needed = BTreeMap::from([
            (
                CellId(0),
                Used {
                    occupied: true,
                    waited_for: false,
                    seen: true,
                },
            ),
            (
                wanted,
                Used {
                    occupied: false,
                    waited_for: true,
                    seen: true,
                },
            ),
            (living_a, Used::default()),
        ]);
        host.waits = BTreeSet::from([(Seat(0), wanted)]);

        host.change_cells(&server, 10);

        {
            let report = report.lock().expect("lock");
            assert_eq!(report.living, 2);
            assert_eq!(report.max_active, 3);
            assert_eq!(report.managed_active, BTreeSet::from([CellId(0)]));
            assert_eq!(report.used_cells, BTreeSet::from([CellId(0), wanted]));
        }
        assert!(matches!(
            host.poll_event(),
            Some(HostEvent::NoRoom {
                seat: Seat(0),
                cell,
            }) if cell == wanted
        ));
        let _ = host.stop(NetTime(1), &mut server);
    }
}
