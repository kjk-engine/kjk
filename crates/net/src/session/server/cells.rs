//! The host's half of a session with several active cells (the cell form,
//! `cells_msg`).
//!
//! **Which form.** A session starts in the classic form. The first step after
//! which two cells are active changes it, and so does a step with a cell of open
//! space, because only the cell form knows crafts that a player only sees
//! (`Server::stepped_universe`). Every
//! player who is loaded is told that the module it plays in is now a cell
//! (`CellActivate::adopt`), and keeps its snapshots. The host sends a player
//! the classic form until the first `CELL_COMMANDS` of that player comes, and
//! takes both kinds of commands until then. A player who joins later starts in
//! the cell form with a keyframe. An install ends the cell form for everybody.
//!
//! **The cells of a player.** The host's loop says which cells each player is
//! sent (`Server::set_interest`). There are at most `MAX_CELLS`. Each of them
//! goes through these stages:
//!
//! ```text
//! Preparing  the host does not run the cell yet          CELL_PREPARE
//! Sending    the cell runs                               CELL_ACTIVATE, keyframe
//! Live       CELL_LOADED came with the right check       CellReady { ready: true }
//! Leaving    the reason ended LEAVE_US ago               CELL_DEACTIVATE,
//!                                                        CellReady { ready: false }
//! ```
//!
//! A portal lets a character through only when its player's cell behind it is
//! live, because the host orders `Action::CellReady` for it. A client that
//! never reports a cell therefore keeps its character where it is.
//!
//! **Sending.** `cells_job` makes one send for all players in one cell. A
//! keyframe goes in parts beside the datagrams. The cell of the character goes
//! first, then a cell for which the character waits, then the others, one at a
//! time.
//!
//! **What a client can do.** Every cell and every epoch that a client names is
//! looked up in the at most `MAX_CELLS` cells of its own set. A client is sent
//! a new keyframe of a cell at most every `KEYFRAME_EVERY_US`.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;
use std::sync::Arc;

use sim::action::Action;
use sim::interest::{CellInterest, SeatInterest, Why};
use sim::{
    Announcement, CellFrame, CellId, CellKind, CrossingEntry, Portal, Seat, SimId, Snapshot,
    TickInput,
};

use super::super::cells_msg::{
    CellAction, CellActivate, CellCommands, CellConfirm, CellDeactivate, CellLoaded, CellNotice,
    CellPlace, CellPrepare, CellStay, Crossing, CrossingRun, Epochs, MAX_CELLS, UniversePart,
    admit_without_cell, of_universe,
};
use super::super::cells_rows::{OWN_BYTES, OwnLimit, Skips, TooLarge, fits};
use super::super::clock::time_us;
use super::super::crossings::CrossingList;
use super::super::drawn::Turns;
use super::super::msg::{ClockReport, Message, can_be_of_a_cell, cells_hold};
use super::super::parts::{HalfRate, Kind, Large, PART, Sender};
use super::cells_job::{
    CellNow, CellsDone, CellsJob, Goal, SentView, Target, TargetCell, TargetDone,
};
use super::{
    Connection, FRAGMENT_PACE_US, IDLE_EVERY, KEYFRAME_EVERY_US, Phase, Server, ServerEvent, Slot,
    applied_at, attach_clock_report, has_room, lookup_view_for_base, send_control,
};
use crate::codec::{CELL_RING, CellState, Confirmed, ServerRing};
use crate::link::Link;
use crate::wire::frame;
use crate::{NetTime, Peer};

/// How long a cell stays in a player's set after its reason has ended.
pub const LEAVE_US: u64 = 5_000_000;
/// A cell in which nothing changes goes in one of so many sends. The character's
/// own cell goes at least every `IDLE_EVERY` ticks, as in the classic form,
/// because its client makes commands only for `HORIZON` ticks past the newest
/// snapshot of it.
const IDLE_SENDS: u64 = 8;
/// New gates go in so many sends, also when nothing changes in any cell. A
/// datagram can be lost.
const GATE_SENDS: u8 = 4;

/// What the host tells its players of a cell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CellAbout {
    /// What a client loads for it.
    pub place: CellPlace,
    /// Its level, to compare it with the client's. Empty space has none.
    pub level: Option<Announcement>,
}

/// One step of the host's universe.
#[derive(Debug, Clone, Copy)]
pub struct CellsStep<'a> {
    pub tick: u64,
    /// The campaign's time.
    pub time_ms: u64,
    /// The cell in which the session began.
    pub primary: CellId,
    /// The cells that ran.
    pub snapshots: &'a BTreeMap<CellId, Arc<Snapshot>>,
    pub frames: &'a BTreeMap<CellId, CellFrame>,
    /// Every portal, at rest (`Portal::at_rest`). The host passes the same list
    /// again until one changes.
    pub portals: &'a Arc<[Portal]>,
    pub crossings: &'a [CrossingEntry],
    /// The portals that each player's character can go through now.
    pub gates: &'a BTreeMap<Seat, Vec<u32>>,
    /// Where the cells are in the galaxy. A cell without star systems is not in it.
    pub places: &'a BTreeMap<CellId, sim::InGalaxy>,
    /// The crafts at the ports of stations that lead into an area, for the players in each cell
    /// (`Universe::crafts_at_ports`). They are read in the ticks in which the server tells them.
    pub ports: &'a BTreeMap<CellId, Vec<sim::CraftAtPort>>,
}

/// Why the host does not move some of the players to another module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupMove {
    /// The seats that would move, by rising number.
    pub movers: Vec<Seat>,
    /// The seats of the players who would stay, by rising number.
    pub stay: Vec<Seat>,
}

impl fmt::Display for GroupMove {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let list = |seats: &[Seat]| {
            let seats: Vec<String> = seats.iter().map(|seat| seat.0.to_string()).collect();
            seats.join(", ")
        };
        write!(
            f,
            "a new module can only be started for all players of a session at once: \
             the players in the seats {} would move, and those in the seats {} would stay",
            list(&self.movers),
            list(&self.stay)
        )
    }
}

/// One cell of a player, for the host's log and for tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellView {
    pub cell: CellId,
    /// The epoch of its stay. None until the host runs the cell.
    pub epoch: Option<u16>,
    /// The client loaded it, so the character can go there.
    pub live: bool,
    /// The reason for it has ended, and it leaves the set soon.
    pub leaving: bool,
}

/// How much the server keeps for a player's cells.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Kept {
    /// The snapshots that the client was sent, in the cell with the most.
    pub views: usize,
    /// The crossings that the client has not confirmed.
    pub crossings: usize,
    /// The datagrams and messages that wait to go.
    pub waiting: usize,
}

/// What the server knows of the host's cells.
#[derive(Debug)]
pub(super) struct HostCells {
    /// The cell that the players of the classic form see.
    classic: CellId,
    tick: u64,
    time_ms: u64,
    now: BTreeMap<CellId, CellNow>,
    portals: Arc<[Portal]>,
    /// The portals of each cell, by rising number.
    doors: BTreeMap<CellId, Vec<Portal>>,
    /// The cells that no player can be sent, because they are too large.
    refused: BTreeSet<CellId>,
}

/// The cells of one player.
#[derive(Debug, Default)]
pub(super) struct SeatCells {
    epochs: Epochs,
    /// The player's client uses the cell form. Until then it is sent the
    /// classic one.
    pub switched: bool,
    /// The last tick that the client can have in the classic form. The cell that
    /// it adopts is not sent again for this tick, because nobody would know
    /// which of the two snapshots the client confirms.
    classic_until: u64,
    /// The cell of the character comes first. There are at most `MAX_CELLS`.
    set: Vec<SeatCell>,
    body: Option<SimId>,
    hidden: Arc<BTreeSet<SimId>>,
    sealed: Arc<BTreeSet<SimId>>,
    crossings: CrossingList,
    gates: Vec<u32>,
    /// How many of the next sends have to go because the gates changed.
    gate_sends: u8,
    half: HalfRate,
    own_limit: OwnLimit,
    /// How many bytes a send has without the crafts that the player only sees, on average.
    other_bytes: usize,
    /// A send waits to go.
    due: bool,
    /// The job that runs for this player.
    encoding: Option<u64>,
    sends: u64,
    paced: VecDeque<Vec<u8>>,
    paced_at: NetTime,
    /// Messages that go after the last part of every cell: a hold, and the
    /// resume after it.
    behind: VecDeque<Vec<u8>>,
}

/// One cell of a player's set.
#[derive(Debug)]
struct SeatCell {
    interest: CellInterest,
    /// When the reason for the cell ended.
    ended: Option<NetTime>,
    /// The urgency in the last `CELL_PREPARE`.
    prepared: Option<bool>,
    /// The client was not told yet that the cell's portals changed.
    doors_changed: bool,
    /// None until the host runs the cell.
    stay: Option<Stay>,
}

/// The mask of a confirmation tells which of so many ticks before the confirmed
/// one the client has.
const MASKED_TICKS: u64 = 8;

/// A cell that the player's client was told to activate.
#[derive(Debug)]
struct Stay {
    epoch: u16,
    /// What the player was sent, by tick.
    views: ServerRing<SentView>,
    confirmed: Confirmed,
    confirmed_mask: u8,
    /// How long the crafts that the player only sees have waited.
    turns: Turns,
    /// The newest keyframe, or the snapshot in the classic form with which the
    /// client began. It is kept until the client confirms a later snapshot.
    pinned: Option<SentView>,
    /// The bytes of the frame that the client was told, when it began with its
    /// snapshots of the classic form.
    adopted: Option<Arc<[u8]>>,
    skips: Skips,
    large: Large,
    keyframe_owed: bool,
    keyframe_at: Option<NetTime>,
    /// The world stopped, and the player has not been sent the last state.
    hold_owed: bool,
    /// The client told that it loaded the cell, with the right check.
    loaded: bool,
}

impl Stay {
    fn new(epoch: u16, adopted: Option<Arc<[u8]>>) -> Stay {
        Stay {
            epoch,
            views: ServerRing::with_capacity(epoch, CELL_RING),
            confirmed: Confirmed::default(),
            confirmed_mask: 0,
            pinned: None,
            loaded: adopted.is_some(),
            adopted,
            skips: Skips::default(),
            turns: Turns::default(),
            large: Large::default(),
            keyframe_owed: false,
            keyframe_at: None,
            hold_owed: false,
        }
    }

    /// What the player's next difference is made against: the newest of its
    /// confirmed snapshot, the ones that it had before it, and the pinned one.
    /// Without any the player needs a keyframe.
    fn base(&self) -> Option<&SentView> {
        if self.keyframe_owed {
            return None;
        }
        let before = || {
            let (_, top) = self.confirmed.0?;
            (0..MASKED_TICKS)
                .filter(|bit| self.confirmed_mask & (1 << bit) != 0)
                .find_map(|bit| self.views.get(top.checked_sub(bit + 1)?))
        };
        let confirmed = self.views.baseline(&self.confirmed).or_else(before);
        let tick = |view: &&SentView| view.state.tick;
        confirmed.into_iter().chain(&self.pinned).max_by_key(tick)
    }

    /// What the player was sent of `tick`, if the host still knows.
    fn sent(&self, tick: u64) -> Option<&SentView> {
        let pinned = self.pinned.as_ref();
        (self.views.get(tick)).or(pinned.filter(|view| view.state.tick == tick))
    }

    /// The player's next snapshot of the cell is a keyframe.
    fn owe_keyframe(&mut self) {
        self.keyframe_owed = true;
        self.confirmed = Confirmed::default();
        self.confirmed_mask = 0;
        self.pinned = None;
        self.adopted = None;
        self.skips = Skips::default();
    }

    /// When a keyframe may start: `KEYFRAME_EVERY_US` after the last one.
    fn keyframe_from(&self) -> NetTime {
        (self.keyframe_at).map_or(NetTime(0), |at| at.plus(KEYFRAME_EVERY_US))
    }

    /// Takes the client's word that it has no snapshot of the cell. Returns
    /// whether the player is owed a keyframe since then.
    ///
    /// A client needs some time to rebuild a keyframe after the last part has
    /// come, and may say this in between. The host believes it only when the
    /// next keyframe could start.
    fn has_nothing(&mut self, now: NetTime) -> bool {
        let has = self.confirmed.0.map(|(_, tick)| tick);
        let rebuilds = now < self.keyframe_from()
            && (self.pinned.as_ref()).is_some_and(|pin| has < Some(pin.state.tick));
        if self.keyframe_owed || self.large.brings_keyframe() || rebuilds {
            return false;
        }
        self.owe_keyframe();
        true
    }

    /// Takes the client's word that it has the snapshot of `tick`.
    fn confirm(&mut self, tick: u64, mask: u8) {
        if self
            .pinned
            .as_ref()
            .is_some_and(|pin| tick >= pin.state.tick)
        {
            self.large.base_arrived();
        }
        if self.views.confirm(&mut self.confirmed, self.epoch, tick)
            || self.confirmed == Confirmed(Some((self.epoch, tick)))
        {
            self.confirmed_mask = mask;
        }
        if self.views.get(tick).is_some() {
            self.adopted = None;
            self.pinned.take_if(|pin| pin.state.tick < tick);
        }
        // Until the client has loaded the cell, it can still name an older view
        // (`CELL_LOADED`, which can arrive after later confirmations).
        if let (true, Some((_, top))) = (self.loaded, self.confirmed.0) {
            self.views.forget_before(top.saturating_sub(MASKED_TICKS));
        }
    }
}

impl SeatCell {
    fn new(interest: CellInterest) -> SeatCell {
        SeatCell {
            interest,
            ended: None,
            prepared: None,
            doors_changed: false,
            stay: None,
        }
    }

    fn is_live(&self) -> bool {
        self.stay.as_ref().is_some_and(|stay| stay.loaded)
    }
}

impl SeatCells {
    /// No cells yet, in a session whose level has the epoch `installed`.
    fn new(installed: u16) -> SeatCells {
        SeatCells {
            epochs: Epochs::after(installed),
            ..SeatCells::default()
        }
    }

    /// The cell of the character.
    pub(super) fn home(&self) -> Option<CellId> {
        self.set.first().map(|cell| cell.interest.cell)
    }

    fn cell(&mut self, cell: CellId) -> Option<&mut SeatCell> {
        (self.set.iter_mut()).find(|has| has.interest.cell == cell)
    }

    /// The stay of `cell` with this epoch.
    fn stay(&mut self, cell: CellId, epoch: u16) -> Option<&mut Stay> {
        let stay = self.cell(cell)?.stay.as_mut()?;
        (stay.epoch == epoch).then_some(stay)
    }

    /// The cells that the client has, which are the ones that `CellReady` was
    /// ordered for.
    fn live(&self) -> impl Iterator<Item = CellId> {
        let live = self.set.iter().filter(|cell| cell.is_live());
        live.map(|cell| cell.interest.cell)
    }

    pub fn views(&self) -> Vec<CellView> {
        (self.set.iter())
            .map(|cell| CellView {
                cell: cell.interest.cell,
                epoch: cell.stay.as_ref().map(|stay| stay.epoch),
                live: cell.is_live(),
                leaving: cell.ended.is_some(),
            })
            .collect()
    }

    pub fn kept(&self) -> Kept {
        let stays = self.set.iter().filter_map(|cell| cell.stay.as_ref());
        Kept {
            views: stays.map(|stay| stay.views.len()).max().unwrap_or(0),
            crossings: self.crossings.listed(u64::MAX).count(),
            waiting: self.paced.len() + self.behind.len(),
        }
    }

    /// What the host orders for the character when the player is gone.
    pub fn left(&self) -> impl Iterator<Item = Action> {
        self.live().map(|cell| SeatCells::ready(cell, false))
    }

    /// Whether something large is on its way to the player.
    pub fn sending(&self) -> bool {
        let mut stays = self.set.iter().filter_map(|cell| cell.stay.as_ref());
        stays.any(|stay| stay.large.sending())
    }

    /// Whether the player still waits for the last state before a hold. A cell
    /// that the client has not loaded yet does not count.
    fn holds_back(&self) -> bool {
        let mut stays = self.set.iter().filter_map(|cell| cell.stay.as_ref());
        stays.any(|stay| stay.hold_owed || (stay.loaded && stay.large.sending()))
    }

    /// Forgets what waits to be sent, and the job that runs.
    fn stop_sending(&mut self) {
        self.due = false;
        self.encoding = None;
        self.paced.clear();
    }

    /// A `CellReady` for the character of this player.
    fn ready(cell: CellId, ready: bool) -> Action {
        Action::CellReady { cell, ready }
    }
}

/// Whether `message` can be inside message 32.
fn of_a_cell(message: &Message) -> bool {
    message
        .to_bytes()
        .first()
        .is_some_and(|kind| can_be_of_a_cell(*kind))
}

impl HostCells {
    /// The epoch and the newest state of the cell in which the player's character is, if the
    /// client has that cell.
    pub(super) fn home_of(&self, cells: &SeatCells) -> Option<(u16, &Snapshot)> {
        let home = cells.set.first().filter(|cell| cell.is_live())?;
        let now = self.now.get(&home.interest.cell)?;
        Some((home.stay.as_ref()?.epoch, &now.snapshot))
    }

    fn activation(
        &self,
        cell: CellId,
        epoch: u16,
        about: Option<&CellAbout>,
    ) -> Option<CellActivate> {
        Some(CellActivate {
            cell,
            epoch,
            adopt: false,
            tick: self.tick,
            frame: self.now.get(&cell)?.frame,
            portals: self.doors.get(&cell).cloned().unwrap_or(Vec::new()),
            level: about.and_then(|about| about.level.clone()),
        })
    }
}

/// The portals of each cell, by rising number.
fn doors(portals: &[Portal]) -> BTreeMap<CellId, Vec<Portal>> {
    let mut doors: BTreeMap<CellId, Vec<Portal>> = BTreeMap::new();
    for portal in portals {
        for cell in BTreeSet::from([portal.spec.cell_a, portal.spec.cell_b]) {
            doors.entry(cell).or_default().push(portal.clone());
        }
    }
    for list in doors.values_mut() {
        list.sort_by_key(|portal| portal.spec.id);
    }
    doors
}

// ---------------------------------------------------------------------------
// The host's side.

impl HostCells {
    fn new(classic: CellId) -> HostCells {
        HostCells {
            classic,
            tick: 0,
            time_ms: 0,
            now: BTreeMap::new(),
            portals: Arc::from([]),
            doors: BTreeMap::new(),
            refused: BTreeSet::new(),
        }
    }

    /// Whether players can be sent `cell` now.
    fn runs(&self, cell: CellId) -> bool {
        self.now.contains_key(&cell) && !self.refused.contains(&cell)
    }

    /// Takes a step. Returns the cells whose portals changed, and the cells
    /// that are refused from now on.
    fn step(&mut self, step: &CellsStep<'_>) -> (BTreeSet<CellId>, Vec<(CellId, TooLarge)>) {
        (self.tick, self.time_ms) = (step.tick, step.time_ms);
        let mut before = std::mem::take(&mut self.now);
        let (mut begin, mut visited) = (BTreeSet::new(), BTreeSet::new());
        for (cell, snapshot) in step.snapshots {
            let Some(frame) = step.frames.get(cell) else {
                continue;
            };
            let last = before.remove(cell);
            let visitors = last.as_ref().map(|last| &last.snapshot.visitors);
            if visitors.is_none() {
                begin.insert(*cell);
            }
            if visitors.is_none_or(|visitors| !Arc::ptr_eq(visitors, &snapshot.visitors)) {
                visited.insert(*cell);
            }
            (self.now).insert(*cell, CellNow::new(snapshot.clone(), *frame, last));
        }
        self.refused.retain(|cell| self.now.contains_key(cell));
        let mut changed = BTreeSet::new();
        if !Arc::ptr_eq(&self.portals, step.portals) && self.portals != *step.portals {
            let doors = doors(step.portals);
            let cells = self.doors.keys().chain(doors.keys());
            changed.extend(cells.filter(|cell| self.doors.get(cell) != doors.get(cell)));
            self.doors = doors;
        }
        self.portals = step.portals.clone();
        let mut refused = Vec::new();
        for cell in visited.union(&changed) {
            let Some(now) = self.now.get(cell) else {
                continue;
            };
            let doors = self.doors.get(cell).map_or(&[][..], Vec::as_slice);
            let snapshot = &*now.snapshot;
            // A new portal or a visitor does not send the players away from a
            // cell that has got more creatures since it began to run.
            let begins = begin.contains(cell) || self.refused.contains(cell);
            match fits(doors, &snapshot.visitors, begins.then_some(snapshot)) {
                Ok(()) => {
                    self.refused.remove(cell);
                }
                Err(why) => {
                    if self.refused.insert(*cell) {
                        refused.push((*cell, why));
                    }
                }
            }
        }
        (changed, refused)
    }
}

/// What a player's cells follow from.
struct World<'a> {
    host: &'a HostCells,
    abouts: &'a BTreeMap<CellId, CellAbout>,
    /// The cells whose portals changed in this step.
    changed: &'a BTreeSet<CellId>,
    epoch: u16,
    now: NetTime,
}

/// What follows for the host from a change of a player's cells.
#[derive(Default)]
struct Follows {
    actions: Vec<(Seat, Action)>,
    events: Vec<ServerEvent>,
}

impl World<'_> {
    /// Tells a player that the module it plays in is a cell now.
    fn adopt(&self, conn: &mut Connection, follows: &mut Follows) {
        let cell = self.host.classic;
        let mut cells = SeatCells::new(self.epoch);
        let epoch = cells.epochs.next_stay();
        let about = self.abouts.get(&cell);
        let (Some(told), Some(now)) = (
            self.host.activation(cell, epoch, about),
            self.host.now.get(&cell),
        ) else {
            return;
        };
        let mut own = SeatCell {
            stay: Some(Stay::new(epoch, Some(now.frame_bytes.clone()))),
            ..SeatCell::new(CellInterest {
                cell,
                why: Why::Body,
                eye: sim::FramePos::new(&now.frame, [0.0; 3]),
                always: Vec::new(),
                drawn: Vec::new(),
                by_sensors: conn.view.as_ref().is_some_and(|view| view.by_sensors),
                waited_for: false,
            })
        };
        if let Some(view) = &conn.view {
            (cells.hidden, cells.sealed) = (view.hidden.clone(), view.sealed.clone());
        }
        // The client has the level. It needs the place to load the cell again
        // after the character left it.
        self.prepare(conn, &mut own, about);
        cells.set.push(own);
        let told = CellActivate {
            adopt: true,
            ..told
        };
        self.tell(conn, &Message::CellActivate(Box::new(told)));
        follows
            .actions
            .push((conn.seat, SeatCells::ready(cell, true)));
        conn.cells = Some(Box::new(cells));
    }

    fn tell(&self, conn: &mut Connection, message: &Message<'_>) {
        send_control(conn, Some(self.now), message.to_bytes());
    }

    /// Tells the client that `cell` is not in the player's set any more, or
    /// that the host does not run it any more.
    fn leave(&self, conn: &mut Connection, cell: &mut SeatCell, follows: &mut Follows) {
        let id = cell.interest.cell;
        if cell.is_live() {
            follows
                .actions
                .push((conn.seat, SeatCells::ready(id, false)));
        }
        let epoch = cell.stay.take().map(|stay| stay.epoch);
        let prepared = cell.prepared.take();
        if epoch.is_some() || prepared.is_some() {
            let gone = CellDeactivate { cell: id, epoch };
            self.tell(conn, &Message::CellDeactivate(gone));
        }
    }

    /// Changes the set of a player to the cells that `wanted` names. A cell
    /// that is not named stays for `LEAVE_US`, as long as there is room.
    fn want(
        &self,
        conn: &mut Connection,
        cells: &mut SeatCells,
        wanted: &SeatInterest,
        follows: &mut Follows,
    ) {
        cells.body = wanted.body;
        cells.hidden = wanted.hidden.clone();
        cells.sealed = wanted.sealed.clone();
        let mut had = std::mem::take(&mut cells.set);
        for interest in wanted.cells.iter().take(MAX_CELLS) {
            let known = (had.iter()).position(|cell| cell.interest.cell == interest.cell);
            cells.set.push(match known {
                Some(at) => SeatCell {
                    interest: interest.clone(),
                    ended: None,
                    ..had.remove(at)
                },
                None => SeatCell::new(interest.clone()),
            });
        }
        for cell in &mut had {
            cell.interest.waited_for = false;
            cell.ended.get_or_insert(self.now);
        }
        had.sort_by_key(|cell| std::cmp::Reverse(cell.ended));
        for mut cell in had {
            let since = cell.ended.map_or(0, |ended| self.now.since(ended));
            if since < LEAVE_US && cells.set.len() < MAX_CELLS {
                cells.set.push(cell);
            } else {
                self.leave(conn, &mut cell, follows);
            }
        }
    }

    /// Tells the client what it has to load for a cell of the player's set,
    /// unless it knows that and how urgent it is.
    fn prepare(&self, conn: &mut Connection, cell: &mut SeatCell, about: Option<&CellAbout>) {
        let urgent = cell.interest.waited_for || cell.interest.why <= Why::Craft;
        let Some(about) = about.filter(|_| cell.prepared != Some(urgent)) else {
            return;
        };
        cell.prepared = Some(urgent);
        let prepare = CellPrepare {
            cell: cell.interest.cell,
            urgent,
            place: about.place.clone(),
        };
        self.tell(conn, &Message::CellPrepare(prepare));
    }

    /// Tells the client what follows from the cells that the host runs now.
    fn settle(&self, slot: &mut Slot, cells: &mut SeatCells, follows: &mut Follows) {
        let conn = &mut slot.conn;
        for cell in &mut cells.set {
            let id = cell.interest.cell;
            let about = self.abouts.get(&id);
            if !self.host.runs(id) {
                if cell.stay.is_some() {
                    self.leave(conn, cell, follows);
                }
                if cell.ended.is_none() {
                    self.prepare(conn, cell, about);
                }
                continue;
            }
            cell.doors_changed |= self.changed.contains(&id);
            let epoch = match &cell.stay {
                // Portals can change often. The client is told only the last
                // change while earlier messages wait for the link.
                Some(stay) if cell.doors_changed && conn.control_queue.is_empty() => stay.epoch,
                Some(_) => continue,
                None => {
                    self.prepare(conn, cell, about);
                    let epoch = cells.epochs.next_stay();
                    cell.stay = Some(Stay::new(epoch, None));
                    cells.due = true;
                    epoch
                }
            };
            cell.doors_changed = false;
            if let Some(told) = self.host.activation(id, epoch, about) {
                self.tell(conn, &Message::CellActivate(Box::new(told)));
            }
        }
        follows.events.extend(note_loaded(slot, cells, self.epoch));
    }
}

/// A player plays once its client has the cell of its character.
fn note_loaded(slot: &mut Slot, cells: &SeatCells, epoch: u16) -> Option<ServerEvent> {
    let has_home = cells.set.first().is_some_and(SeatCell::is_live);
    if slot.conn.loaded == Some(epoch) || !has_home {
        return None;
    }
    slot.conn.loaded = Some(epoch);
    Some(ServerEvent::Loaded {
        peer: slot.peer,
        epoch,
    })
}

impl Server {
    /// Whether the session has several active cells.
    pub fn in_cell_form(&self) -> bool {
        self.cells.is_some()
    }

    /// Says what `cell` is. The host calls this before any player needs the
    /// cell. An install forgets it.
    pub fn describe_cell(&mut self, cell: CellId, about: CellAbout) {
        self.abouts.insert(cell, about);
    }

    /// Forgets what `cell` is. No player needs it any more, and it is not active.
    pub fn forget_cell(&mut self, cell: CellId) {
        self.abouts.remove(&cell);
    }

    /// The cells that players have or need. The host makes them active and
    /// keeps them active.
    pub fn cells_in_use(&self) -> BTreeSet<CellId> {
        let mut used = BTreeSet::new();
        for slot in self.connections.iter().flatten() {
            let cells = slot.conn.cells.as_ref();
            used.extend(
                cells
                    .iter()
                    .flat_map(|cells| &cells.set)
                    .map(|cell| cell.interest.cell),
            );
            if !cells.is_some_and(|cells| cells.switched) {
                used.extend(self.cells.as_ref().map(|host| host.classic));
            }
        }
        used
    }

    /// Whether a new module can be started for the players in the seats
    /// `movers` alone. It can only be started for everybody.
    pub fn can_move(&self, movers: &[Seat]) -> Result<(), GroupMove> {
        let stay: Vec<Seat> = (self.connections.iter().flatten())
            .map(|slot| slot.conn.seat)
            .filter(|seat| !movers.contains(seat))
            .collect();
        if stay.is_empty() {
            return Ok(());
        }
        let mut movers = movers.to_vec();
        movers.sort_unstable();
        movers.dedup();
        Err(GroupMove { movers, stay })
    }

    /// Runs `change` for every player who has cells, and carries out what
    /// follows.
    fn change_cells(
        &mut self,
        now: NetTime,
        changed: &BTreeSet<CellId>,
        mut change: impl FnMut(&World<'_>, &mut Slot, &mut Follows),
    ) {
        let Some(host) = self.cells.as_deref() else {
            return;
        };
        let world = World {
            host,
            abouts: &self.abouts,
            changed,
            epoch: self.epoch,
            now,
        };
        let mut follows = Follows::default();
        for slot in self.connections.iter_mut().flatten() {
            if slot.conn.joined {
                change(&world, slot, &mut follows);
            }
        }
        self.actions.extend(follows.actions);
        self.events.extend(follows.events);
    }

    /// The host's universe took a step with `input`. This is `stepped` for a
    /// host that can have several active cells. As long as only one is active,
    /// and it is no open space, it does the same as `stepped_shared`. After
    /// `reloaded_outside` the players are always in the cell form.
    pub fn stepped_universe(&mut self, now: NetTime, input: &TickInput, step: CellsStep<'_>) {
        let is_space = |cell| {
            let frame: Option<&CellFrame> = step.frames.get(cell);
            frame.is_some_and(|frame| matches!(frame.kind, CellKind::Space))
        };
        let has_one = step.snapshots.len() < 2 && !step.snapshots.keys().any(is_space);
        let is_outside = self.is_outside;
        if self.cells.is_none() && has_one && !is_outside {
            if let Some(snapshot) = step.snapshots.get(&step.primary) {
                self.stepped_shared(now, input, snapshot.clone());
            }
            return;
        }
        let host = (self.cells).get_or_insert_with(|| Box::new(HostCells::new(step.primary)));
        let (changed, refused) = host.step(&step);
        let too_large = |(cell, why)| ServerEvent::CellRefused { cell, why };
        self.events.extend(refused.into_iter().map(too_large));
        let classic = step.snapshots.get(&host.classic);
        let is_classic = |slot: &Slot| slot.conn.joined && !slot.conn.is_switched();
        let has_classic = self.connections.iter().flatten().any(is_classic);
        // A client that still loads the area of the install has no level for
        // the snapshots of a cell outside of it.
        match classic.filter(|_| has_classic && !is_outside) {
            Some(snapshot) => self.stepped_shared(now, input, snapshot.clone()),
            None => {
                self.idle_ticks = 0;
                if !has_classic {
                    self.forget_classic();
                }
                self.keep_input(now, step.tick, input);
                self.note_step(now, step.tick, false);
            }
        }
        let mut crossings: BTreeMap<CellId, Vec<Crossing>> = BTreeMap::new();
        for entry in step.crossings {
            crossings
                .entry(entry.source_cell)
                .or_default()
                .push(Crossing {
                    tick: step.tick,
                    source: entry.source_cell,
                    target: entry.target_cell,
                    entity: entry.sim_id,
                    portal: Some(entry.portal_id),
                });
        }
        self.change_cells(now, &changed, |world, slot, follows| {
            let conn = &mut slot.conn;
            let Some(mut cells) = conn.cells.take() else {
                let ready = conn.loaded == Some(world.epoch) && conn.bases.large.base_ready();
                if ready && is_outside {
                    conn.begin_in_cells(world.epoch);
                } else if ready && world.host.runs(world.host.classic) {
                    world.adopt(conn, follows);
                }
                return;
            };
            let gates = (step.gates.get(&conn.seat)).map_or_else(Vec::new, Vec::clone);
            if cells.gates != gates {
                (cells.gates, cells.gate_sends) = (gates, GATE_SENDS);
            }
            cells.cross(&crossings);
            world.settle(slot, &mut cells, follows);
            slot.conn.cells = Some(cells);
        });
        self.tell_contacts_of_cells(now, step.tick);
        self.tell_places(now, step.tick, step.places);
        self.tell_ports(now, step.tick, step.ports);
    }

    /// Forgets the snapshots of the classic form, when no player uses it.
    fn forget_classic(&mut self) {
        if !self.ring.is_empty() {
            self.ring.begin_epoch(self.epoch);
            self.cache.clear();
            self.newest_whole = None;
        }
    }

    /// Says which cells the players are sent, and from which place they see
    /// them. The host calls this for all players every few ticks, and after a
    /// crossing.
    ///
    /// In a session with one cell this only matters for a player for whom the
    /// host added something (`sim::interest::AddedInterest`).
    pub fn set_interest(&mut self, now: NetTime, wanted: &[SeatInterest]) {
        for wanted in wanted {
            let slot = self.connections.get_mut(usize::from(wanted.seat.0));
            if let Some(slot) = slot.and_then(Option::as_mut) {
                slot.conn.see(wanted);
            }
        }
        let mut by_seat: BTreeMap<Seat, &SeatInterest> = BTreeMap::new();
        by_seat.extend(wanted.iter().map(|wanted| (wanted.seat, wanted)));
        self.change_cells(now, &BTreeSet::new(), |world, slot, follows| {
            if let Some(wanted) = by_seat.get(&slot.conn.seat)
                && let Some(mut cells) = slot.conn.cells.take()
            {
                world.want(&mut slot.conn, &mut cells, wanted, follows);
                world.settle(slot, &mut cells, follows);
                slot.conn.cells = Some(cells);
            }
        });
    }

    /// Lets the players who came while the session has several active cells
    /// begin in the cell form. They get their cells with the next interest.
    pub(super) fn join_cells(&mut self) {
        for slot in self.connections.iter_mut().flatten() {
            if !slot.conn.joined {
                slot.conn.joined = true;
                slot.conn.begin_in_cells(self.epoch);
            }
        }
    }

    /// The last tick that the server knows of the world.
    pub fn newest_tick(&self) -> Option<u64> {
        match &self.cells {
            Some(host) => Some(host.tick),
            None => self.ring.newest().map(|newest| newest.tick),
        }
    }

    // -----------------------------------------------------------------
    // Stops and installs.

    /// The world holds after `tick`. Every player in the cell form gets the
    /// last state of each cell that its client has, and the hold after it.
    pub(super) fn hold_cells(&mut self, tick: u64) {
        let Some(host) = self.cells.as_deref() else {
            return;
        };
        for slot in self.connections.iter_mut().flatten() {
            let Some(cells) = slot.conn.switched_cells() else {
                continue;
            };
            cells.stop_sending();
            for cell in &mut cells.set {
                let runs = host.runs(cell.interest.cell);
                if let Some(stay) = cell.stay.as_mut().filter(|stay| stay.loaded && runs) {
                    // A large snapshot that is on its way is not given up. What
                    // has changed since then goes after it. Each action that a
                    // break lets through is a hold after one more tick, and a
                    // slow link would never get to the end.
                    stay.hold_owed = !stay.has_all_of(tick);
                }
            }
            cells.behind.clear();
            let payload = &cells_hold(tick);
            (cells.behind).push_back(Message::Hold { payload }.to_bytes());
            slot.conn.forget_report();
        }
    }

    /// Stops the players in the cell form for an install that `message` tells
    /// of. They get no snapshot with it. The install's result is sent to them.
    pub(super) fn stop_cells(&mut self, message: &[u8]) {
        for slot in self.connections.iter_mut().flatten() {
            if let Some(cells) = slot.conn.switched_cells() {
                cells.stop_sending();
                slot.conn.forget_report();
                send_control(&mut slot.conn, None, message.to_vec());
            }
        }
    }

    /// A player is gone, so no cell is ready for its character any more. While
    /// the world stands still, what the player asked for last still waits. It is
    /// dropped, because the next player in the seat did not ask for it.
    pub(super) fn leave_cells(&mut self, conn: &Connection) {
        if self.cells.is_some() && self.phase != Phase::Running {
            // A break ends for everybody, also when the one who ended it is gone.
            self.actions.retain(|(seat, action)| {
                *seat != conn.seat || matches!(action, Action::CellReady { .. } | Action::Resume)
            });
        }
        let left = conn.cells.iter().flat_map(|cells| cells.left());
        self.actions.extend(left.map(|action| (conn.seat, action)));
    }

    /// An install ends the cell form. The clients drop their cells when they
    /// read `Installed`, and are then sent the result in the classic form.
    pub(super) fn end_cell_form(&mut self) {
        self.cells = None;
        self.abouts.clear();
        for slot in self.connections.iter_mut().flatten() {
            // The epochs of the cells begin again, so an old one says nothing about a new cell.
            (slot.conn.place, slot.conn.ports) = (None, None);
            if let Some(cells) = slot.conn.cells.take() {
                slot.conn.stash_unknown |= cells.switched;
            }
        }
    }

    // -----------------------------------------------------------------
    // What the clients say.

    /// The client loaded a cell.
    pub(super) fn cell_loaded(&mut self, from: Peer, loaded: CellLoaded) {
        let at = self.peer_to_slot.get(&from).copied();
        let slot = at.and_then(|at| self.connections[at].as_mut());
        let Some(slot) = slot else {
            return;
        };
        let Some(mut cells) = slot.conn.cells.take() else {
            return;
        };
        if let Some(stay) = cells.stay(loaded.cell, loaded.epoch)
            && !stay.loaded
            && !stay.large.sending()
        {
            let sent = stay.sent(loaded.tick).map(|view| view.state.check);
            if sent == Some(loaded.check) {
                stay.loaded = true;
                stay.confirm(loaded.tick, 0);
                let ready = SeatCells::ready(loaded.cell, true);
                self.actions.push((slot.conn.seat, ready));
            } else {
                stay.owe_keyframe();
                cells.due = true;
            }
        }
        self.events.extend(note_loaded(slot, &cells, self.epoch));
        slot.conn.cells = Some(cells);
    }

    /// Something the player asks of a cell.
    pub(super) fn cell_action(&mut self, from: Peer, asked: CellAction) {
        let installing = matches!(self.phase, Phase::Installing { .. });
        let Some(seat) = self.connection(from).map(|conn| conn.seat) else {
            return;
        };
        let room = has_room(&self.actions, seat, &asked.action) && !installing;
        let now = (self.cells.as_deref()).and_then(|host| host.now.get(&asked.cell));
        let newest = now.map(|now| now.snapshot.clone());
        let Some(conn) = self.connection_mut(from) else {
            return;
        };
        let there = conn.cells.as_mut().and_then(|cells| cells.cell(asked.cell));
        let stay = there
            .and_then(|cell| cell.stay.as_ref())
            .map(|stay| CellStay {
                epoch: stay.epoch,
                loaded: stay.loaded,
            });
        match asked.admit(stay, newest.as_deref(), room) {
            Ok(action) => self.actions.push((seat, action)),
            Err(_) => conn.stats.actions_dropped += 1,
        }
    }

    /// Takes a `CELL_COMMANDS` frame. The first one says that the client is in
    /// the cell form now.
    pub(super) fn take_cell_commands(&mut self, now: NetTime, from: Peer, told: &CellCommands) {
        let Some(&at) = self.peer_to_slot.get(&from) else {
            return;
        };
        let Some(slot) = self.connections[at].as_mut() else {
            return;
        };
        let conn = &mut slot.conn;
        let Some(cells) = conn.cells.as_deref_mut() else {
            conn.stats.dropped += 1;
            return;
        };
        if !cells.switched {
            let waits = conn.bases.due || conn.bases.encoding.is_some();
            let tick = self.cells.as_deref().map_or(0, |host| host.tick);
            cells.classic_until = tick.saturating_sub(u64::from(waits));
            cells.switched = true;
            cells.due = true;
            conn.paced_fragments.clear();
            conn.bases.due = false;
            conn.bases.encoding = None;
        }
        cells.crossings.confirm(told.crossings);
        for CellConfirm {
            cell,
            epoch,
            tick,
            mask,
        } in &told.confirms
        {
            let Some(stay) = cells.stay(*cell, *epoch) else {
                continue;
            };
            let Some(tick) = *tick else {
                cells.due |= stay.has_nothing(now);
                continue;
            };
            let began = stay.pinned.as_ref().map_or(0, |pin| pin.state.tick);
            if let Some(frame) = &stay.adopted
                && tick > began
                && stay.views.get(tick).is_none()
                && let Some(parts) = (self.ring.get(tick))
                    .and_then(|stepped| lookup_view_for_base(&conn.bases, stepped))
            {
                let state = CellState::of(tick, (*parts).clone(), frame.clone(), None);
                let commands =
                    applied_at(&self.applied, tick).map_or_else(Arc::default, Arc::clone);
                stay.pinned = Some(SentView::adopted(state, commands));
            }
            stay.confirm(tick, *mask);
        }
        self.take_run(now, at, self.epoch, &told.run);
    }

    // -----------------------------------------------------------------
    // Sending.

    /// The next send that is due, for all players of `to` whose characters are
    /// in one cell.
    pub(super) fn cells_job(
        &mut self,
        now: NetTime,
        to: impl Fn(Peer) -> bool,
    ) -> Option<CellsJob> {
        let host = self.cells.as_deref()?;
        let running = match self.phase {
            Phase::Running => true,
            Phase::Held { .. } => false,
            Phase::Installing { .. } | Phase::Waiting { .. } => return None,
        };
        let stepped = self.last.map_or(now, |(_, at)| at);
        let tick_us = time_us(self.config.rate, 1) as u64;
        let mut job = CellsJob {
            id: self.next_encode_id + 1,
            encode_gen: self.encode_gen,
            many_seats: self.config.seats > 4,
            input: applied_at(&self.applied, host.tick).map_or_else(Arc::default, Arc::clone),
            cells: Vec::new(),
            targets: Vec::new(),
        };
        let mut home = None;
        let len = self.connections.len();
        for turn in 0..len {
            let Some(slot) = self.connections[(self.poll_cursor + turn) % len].as_mut() else {
                continue;
            };
            let conn = &mut slot.conn;
            if !to(slot.peer) || conn.throttle.blocked(now) {
                continue;
            }
            let Some(mut cells) = conn.cells.take() else {
                continue;
            };
            if cells.can_start(conn, running) && *home.get_or_insert(cells.home()) == cells.home() {
                let moment = Moment {
                    now,
                    running,
                    since_us: now.since(stepped),
                    tick_us,
                    many_seats: job.many_seats,
                };
                match cells.target(conn, host, &moment, &mut job.cells) {
                    Some(target) => {
                        cells.encoding = Some(job.id);
                        job.targets.push(target);
                    }
                    None => attach_clock_report(conn, &mut self.scratch),
                }
            }
            conn.cells = Some(cells);
        }
        if job.targets.is_empty() {
            return None;
        }
        self.next_encode_id = job.id;
        Some(job)
    }

    /// Makes every send that is due to the players of `to` at once.
    pub(super) fn send_cells(&mut self, now: NetTime, to: impl Fn(Peer) -> bool) {
        while let Some(job) = self.cells_job(now, &to) {
            self.finish_cells(now, job.run());
        }
    }

    /// Takes the finished sends of a job.
    pub(super) fn finish_cells(&mut self, now: NetTime, done: CellsDone) {
        for target in done.targets {
            let slot = self.connections.get_mut(usize::from(target.seat.0));
            let Some(slot) = slot.and_then(Option::as_mut) else {
                continue;
            };
            let conn = &mut slot.conn;
            let Some(mut cells) = conn.cells.take() else {
                continue;
            };
            if conn.id == target.conn_id && cells.encoding == Some(done.id) {
                cells.encoding = None;
                if done.encode_gen == self.encode_gen {
                    cells.sent(conn, now, target);
                    attach_clock_report(conn, &mut self.scratch);
                }
            }
            conn.cells = Some(cells);
        }
    }

    /// When the player's cells next have something to send.
    pub(super) fn cells_deadline(&self, conn: &Connection) -> Option<NetTime> {
        let cells = conn.cells.as_deref()?;
        let ready = NetTime(0);
        let starts = match self.phase {
            Phase::Running => cells.can_start(conn, true).then_some(ready),
            Phase::Held { .. } => cells.can_start(conn, false).then_some(ready),
            Phase::Installing { .. } | Phase::Waiting { .. } => None,
        };
        let parts = cells.next_part(conn);
        let paced = (!cells.paced.is_empty()).then_some(cells.paced_at);
        let behind =
            !cells.behind.is_empty() && !cells.holds_back() && conn.control_queue.is_empty();
        let behind = behind.then_some(ready);
        [starts, parts, paced, behind].into_iter().flatten().min()
    }

    // -----------------------------------------------------------------
    // Notices.

    /// Tells `seat`'s player of something that happens in `cell`: a screen, a
    /// sound, an explosion or the notices of a mod. A player whose client does
    /// not have the cell is not told. Returns whether the player is told.
    pub fn tell_in_cell(&mut self, seat: Seat, cell: CellId, message: Message<'_>) -> bool {
        let classic = self.cells.as_ref().map(|host| host.classic);
        let slot = self.connections.get_mut(usize::from(seat.0));
        let Some(conn) = slot.and_then(Option::as_mut).map(|slot| &mut slot.conn) else {
            return false;
        };
        if conn.hides(&message) {
            return false;
        }
        // A sound is worth nothing later, so it does not wait for the link.
        let waits = !matches!(message, Message::Sound(_) | Message::Explosion(_));
        let bytes = match conn.switched_cells() {
            Some(cells) => cells.notice(cell, message),
            None => (classic.is_none_or(|classic| classic == cell)).then(|| message.to_bytes()),
        };
        let Some(bytes) = bytes else {
            return false;
        };
        if !waits && !conn.control_queue.is_empty() {
            conn.stats.effects_dropped += 1;
            return false;
        }
        send_control(conn, None, bytes);
        true
    }
}

/// The most bytes of a send for the crafts that a player only sees and for their shots, on a slow
/// link and on a fast one. The places of 300 ships within 8 km need 1,100 bytes in each send, and
/// their shots 300 bytes. That is 88 KB/s.
const DRAWN_BYTES: [usize; 3] = [300, 800, 1_400];
/// These crafts get only what everything else leaves of so many bytes in a send, but always the
/// first number of `DRAWN_BYTES`. With 62.5 sends in a second that is 138 KB/s.
const SEND_BYTES: usize = 2_200;

/// The bytes for the crafts that the player of `conn` only sees. `own_bytes` is what the link
/// lets through of the other rows (`OWN_BYTES`). These crafts get what `others`, the bytes of
/// everything else, leave of a send, and of the player's highest rate if there is one. So they
/// lose detail first.
fn drawn_bytes(own_bytes: usize, conn: &Connection, tick_us: u64, others: usize) -> usize {
    let step = OWN_BYTES.iter().position(|bytes| *bytes == own_bytes);
    let most = DRAWN_BYTES[step.unwrap_or(0)];
    let every_us = tick_us * u64::from(conn.every.max(1));
    let free = SEND_BYTES.saturating_sub(others).max(DRAWN_BYTES[0]);
    let limit = conn.throttle.per_send(every_us);
    let left = limit.map_or(free, |limit| limit.saturating_sub(others).min(free));
    left.min(most)
}

/// The time of a send.
struct Moment {
    now: NetTime,
    running: bool,
    since_us: u64,
    /// How long a tick is.
    tick_us: u64,
    /// The session has more than 4 seats.
    many_seats: bool,
}

impl Stay {
    /// Whether the client has the state after `tick` with everything that its
    /// player may know of.
    fn has_all_of(&self, tick: u64) -> bool {
        (self.base()).is_some_and(|base| base.state.tick == tick && base.is_all)
    }

    /// Whether a send of the cell can start, apart from the time of a keyframe.
    fn is_free(&self) -> bool {
        self.large.base_ready() && !self.large.sending()
    }
}

impl SeatCells {
    /// Whether a send to `conn` can start.
    fn can_start(&self, conn: &Connection, running: bool) -> bool {
        let owes = || {
            let mut stays = self.set.iter().filter_map(|cell| cell.stay.as_ref());
            stays.any(|stay| stay.hold_owed && stay.is_free())
                && !self.sending()
                && conn.control_queue.is_empty()
                && conn.link.has_room(PART + Large::HEAD)
        };
        self.switched
            && !self.set.is_empty()
            && self.encoding.is_none()
            && self.paced.is_empty()
            && if running { self.due } else { owes() }
    }

    /// The places of the cells in the order in which they are sent: the
    /// character's cell, then a cell for which the character waits, then the
    /// others.
    fn order(&self) -> Vec<usize> {
        let mut order: Vec<usize> = (0..self.set.len()).collect();
        order.sort_by_key(|at| (*at > 0, !self.set[*at].interest.waited_for, *at));
        order
    }

    /// Whether the client can be sent differences of the character's cell.
    fn home_runs(&self) -> bool {
        let home = self.set.first().and_then(|cell| cell.stay.as_ref());
        home.is_some_and(|stay| stay.is_free() && stay.base().is_some())
    }

    /// What this player is sent now. `picked` are the cells of the job, to
    /// which the player's cells are added.
    fn target(
        &mut self,
        conn: &Connection,
        host: &HostCells,
        moment: &Moment,
        picked: &mut Vec<CellNow>,
    ) -> Option<Target> {
        self.due = false;
        let home_runs = self.home_runs();
        let room = conn.control_queue.is_empty() && conn.link.has_room(PART + Large::HEAD);
        // Only one keyframe is on its way at a time.
        let mut sending = self.sending();
        let mut cells = Vec::new();
        for at in self.order() {
            let cell = &mut self.set[at];
            let id = cell.interest.cell;
            let Some(stay) = cell.stay.as_mut().filter(|stay| stay.is_free()) else {
                continue;
            };
            let Some(now) = host.now.get(&id).filter(|_| host.runs(id)) else {
                continue;
            };
            if moment.running && stay.adopted.is_some() && host.tick <= self.classic_until {
                continue;
            }
            let goal = match (moment.running, stay.hold_owed) {
                (true, _) => Goal::Send,
                (false, true) => Goal::Hold,
                (false, false) => continue,
            };
            let base =
                (stay.base()).filter(|base| goal == Goal::Send || base.state.tick < host.tick);
            match base {
                Some(base) if base.state.tick >= host.tick => continue,
                Some(_) => {}
                None => {
                    let early = goal == Goal::Send && moment.now < stay.keyframe_from();
                    // The character's cell comes first. Before a hold the client
                    // must get every cell, whether or not it has that one.
                    let after_home = goal == Goal::Send && at > 0 && !home_runs;
                    if sending || !room || early || after_home {
                        continue;
                    }
                    sending = true;
                }
            }
            let known = picked.iter().position(|cell| cell.cell == id);
            let last = stay.views.newest().map_or(0, |sent| sent.state.tick);
            cells.push(TargetCell {
                now: known.unwrap_or_else(|| {
                    picked.push(now.clone());
                    picked.len() - 1
                }),
                epoch: stay.epoch,
                goal,
                base: base.cloned(),
                had: stay.sent(host.tick).map(|view| view.state.check),
                own: at == 0,
                eye: cell.interest.eye,
                always: cell.interest.always.clone(),
                with_idle: at == 0 && host.tick >= last + u64::from(IDLE_EVERY),
                drawn: cell.interest.drawn.clone(),
                by_sensors: cell.interest.by_sensors,
                skips: std::mem::take(&mut stay.skips),
                turns: std::mem::take(&mut stay.turns),
            });
        }
        if cells.is_empty() {
            return None;
        }
        self.sends += 1;
        let own_bytes = self.own_limit.at(moment.now, &conn.link.stats());
        let new_gates = self.gate_sends > 0;
        self.gate_sends = self.gate_sends.saturating_sub(1);
        let crossed = self.crossings.listed(host.tick);
        Some(Target {
            seat: conn.seat,
            conn_id: conn.id,
            body: self.body,
            hidden: self.hidden.clone(),
            sealed: self.sealed.clone(),
            crossed: crossed.map(|crossing| crossing.entity).collect(),
            universe: UniversePart {
                tick: host.tick,
                since_us: moment.since_us,
                every: conn.every,
                time_ms: host.time_ms,
                gates: self.gates.clone(),
                crossings: self.known_crossings(host.tick),
            },
            with_idle: new_gates || self.sends.is_multiple_of(IDLE_SENDS),
            own_bytes: match moment.many_seats {
                true => OWN_BYTES[0],
                false => own_bytes,
            },
            drawn_bytes: drawn_bytes(own_bytes, conn, moment.tick_us, self.other_bytes),
            cells,
        })
    }

    /// Takes what a job made for this player.
    fn sent(&mut self, conn: &mut Connection, now: NetTime, target: TargetDone) {
        for done in target.cells {
            if done.too_large.is_some() {
                conn.control_failed = done.too_large;
                return;
            }
            let Some(stay) = self.stay(done.cell, done.epoch) else {
                continue;
            };
            stay.skips = done.skips;
            stay.turns = done.turns;
            if let Some((kind, bytes)) = done.reliable {
                match kind {
                    Kind::Difference => conn.stats.reliable_deltas += 1,
                    Kind::Keyframe | Kind::Install => {
                        conn.stats.keyframes += 1;
                        stay.owe_keyframe();
                        stay.keyframe_owed = false;
                        stay.keyframe_at = Some(now);
                    }
                }
                stay.large.start(Sender {
                    cell: done.cell.0,
                    epoch: done.epoch,
                    tick: done.view.state.tick,
                    bytes,
                    kind,
                });
                stay.pinned = Some(done.view.clone());
                stay.hold_owed = false;
            }
            stay.views.push(done.view);
        }
        if !target.payloads.is_empty() {
            let bytes: usize = target.payloads.iter().map(Vec::len).sum();
            let others = bytes.saturating_sub(target.drawn_bytes);
            self.other_bytes = (7 * self.other_bytes + others) / 8;
            conn.stats.snapshots += 1;
            conn.stats.fragments += target.payloads.len() as u64 - 1;
        }
        self.paced.extend(target.payloads);
        self.flush(&mut conn.link, now);
    }

    /// Sends the next datagram that waits. They go one by one, because a
    /// router drops several that come at once.
    fn flush(&mut self, link: &mut Link, now: NetTime) {
        if now >= self.paced_at
            && let Some(payload) = self.paced.pop_front()
        {
            let _ = link.queue_unreliable(frame::CELLS, &payload);
            self.paced_at = now.plus(FRAGMENT_PACE_US);
        }
    }

    /// The first cell with parts to send, by the order of the cells.
    fn first_large(&self) -> Option<usize> {
        let large = |at: &usize| {
            let stay = self.set[*at].stay.as_ref();
            stay.is_some_and(|stay| stay.large.sending())
        };
        self.order().into_iter().find(large)
    }

    /// Whether the parts of the cell at `at` go beside the datagrams of the
    /// character's cell, so that they may only take a part of the link.
    fn goes_beside(&self, at: usize) -> bool {
        at > 0 && self.home_runs() && self.behind.is_empty()
    }

    /// Sends the next parts, and after the last one what waits behind them.
    fn send_parts(&mut self, conn: &mut Connection, now: NetTime) {
        if !conn.control_queue.is_empty() {
            return;
        }
        if let Some(at) = self.first_large() {
            let beside = self.goes_beside(at);
            if let Some(stay) = &mut self.set[at].stay {
                conn.stats.snapshot_parts += match beside {
                    true => stay.large.send_beside(now, &mut self.half, &mut conn.link),
                    false => stay.large.send(&mut conn.link),
                };
            }
        }
        while !self.holds_back()
            && let Some(message) = self.behind.pop_front()
        {
            send_control(conn, Some(now), message);
        }
    }

    /// When the next part can go. None when it waits for the client's acks.
    fn next_part(&self, conn: &Connection) -> Option<NetTime> {
        let at = self.first_large()?;
        let large = &self.set[at].stay.as_ref()?.large;
        if !conn.control_queue.is_empty() || !large.can_send(&conn.link) {
            return None;
        }
        match self.goes_beside(at) {
            false => Some(NetTime(0)),
            true => (conn.link.unacked_bytes() <= conn.link.round_trip_bytes() / 4)
                .then(|| self.half.free_at()),
        }
    }

    /// Takes the client's acks after a packet of its came in. The time to the
    /// next keyframe counts from when the client has the last one, so a slow
    /// link is not filled with keyframes.
    pub fn heard(&mut self, link: &Link, now: NetTime) {
        for stay in self.set.iter_mut().filter_map(|cell| cell.stay.as_mut()) {
            let waited = stay.large.brings_keyframe();
            stay.large.heard(link);
            if waited && !stay.large.brings_keyframe() {
                stay.keyframe_at = Some(now);
            }
        }
    }

    /// Lists the crossings between cells that the player sees. The entity's
    /// row goes in both cells at once.
    fn cross(&mut self, crossings: &BTreeMap<CellId, Vec<Crossing>>) {
        let live: BTreeSet<CellId> = self.live().collect();
        for crossing in live.iter().filter_map(|cell| crossings.get(cell)).flatten() {
            if live.contains(&crossing.target) && !self.hidden.contains(&crossing.entity) {
                self.crossings.add(*crossing, |cell| live.contains(&cell));
                self.due = true;
            }
        }
    }

    /// The crossings for a send. An entity can go out of sight after its crossing was listed. The
    /// list has a number for each crossing, so the crossing stays, and its entity becomes
    /// "nobody".
    fn known_crossings(&self, tick: u64) -> CrossingRun {
        let mut run = self.crossings.run(tick);
        for crossing in &mut run.entries {
            if self.hidden.contains(&crossing.entity) {
                crossing.entity = sim::NOBODY;
            }
        }
        run
    }

    /// Whether a send is due after `tick` for a player who gets one every
    /// `every` ticks. All players in a cell get theirs after the same tick, so
    /// that one job makes them.
    fn is_due(&self, tick: u64, every: u8) -> bool {
        let home = self.home().map_or(0, |cell| u64::from(cell.0));
        (tick + home).is_multiple_of(u64::from(every.max(1)))
    }

    /// Notes that a step was taken.
    pub fn note_step(&mut self, tick: u64, every: u8) {
        self.due |= self.is_due(tick, every);
    }

    /// The world runs again, and `resume` says so. It goes after a hold that
    /// waits for the last part of a cell. A hold that waits for a cell of which
    /// nothing has gone is left out, because the client does not need it now.
    fn resume(&mut self, conn: &mut Connection, now: NetTime, resume: &[u8]) {
        for stay in self.set.iter_mut().filter_map(|cell| cell.stay.as_mut()) {
            stay.hold_owed = false;
        }
        if !self.holds_back() {
            self.behind.clear();
        }
        self.due = true;
        self.behind.push_back(resume.to_vec());
        self.send_parts(conn, now);
    }

    /// `message` inside message 32, if the client has `cell`.
    fn notice(&mut self, cell: CellId, message: Message<'_>) -> Option<Vec<u8>> {
        let there = self.cell(cell).filter(|cell| cell.is_live())?;
        let notice = CellNotice {
            cell,
            epoch: there.stay.as_ref()?.epoch,
            message: Box::new(message),
        };
        of_a_cell(&notice.message).then(|| Message::CellNotice(notice).to_bytes())
    }
}

/// An action of message 7, as the universe takes it. In the cell form it must
/// be for the whole universe. A player who still uses the classic form acts in
/// the cell that the classic form shows.
pub(super) fn action_without_cell(
    host: Option<&HostCells>,
    switched: bool,
    action: Action,
) -> Option<Action> {
    admit_without_cell(&action, switched).ok()?;
    match host {
        Some(host) if !of_universe(&action) => Some(action.in_cell(host.classic)),
        _ => Some(action),
    }
}

impl Connection {
    /// The player has no cell yet, and gets the first ones with the next
    /// interest. Its client takes no snapshots in the classic form from now on.
    fn begin_in_cells(&mut self, epoch: u16) {
        self.bases.forget();
        self.bases.due = false;
        self.bases.encoding = None;
        self.paced_fragments.clear();
        self.cells = Some(Box::new(SeatCells {
            switched: true,
            ..SeatCells::new(epoch)
        }));
    }

    /// Reports of commands before a stop mean nothing after it.
    pub(super) fn forget_report(&mut self) {
        self.report = ClockReport::default();
        self.report_due = false;
    }

    /// Sends the datagrams and the parts of the player's cells that can go now.
    pub(super) fn transmit_cells(&mut self, now: NetTime) {
        if let Some(mut cells) = self.cells.take() {
            cells.flush(&mut self.link, now);
            cells.send_parts(self, now);
            self.cells = Some(cells);
        }
    }

    /// Takes what a resume means for a player in the cell form. Returns whether
    /// the player is in it.
    pub(super) fn resume_cells(&mut self, now: NetTime, resume: &[u8]) -> bool {
        let switched = self.is_switched();
        if switched && let Some(mut cells) = self.cells.take() {
            cells.resume(self, now, resume);
            self.cells = Some(cells);
        }
        switched
    }

    /// The player's cells, when its client uses the cell form.
    pub(super) fn switched_cells(&mut self) -> Option<&mut SeatCells> {
        self.cells.as_deref_mut().filter(|cells| cells.switched)
    }

    /// Whether the player's client uses the cell form.
    pub(super) fn is_switched(&self) -> bool {
        self.cells.as_ref().is_some_and(|cells| cells.switched)
    }

    /// For how many ticks nothing has happened for this player. `classic` is
    /// the number for the cell of the classic form. It says nothing of the
    /// cells of a player in the cell form (`Target::with_idle` is for them).
    pub(super) fn idle_ticks(&self, classic: u32) -> u32 {
        if self.is_switched() { 0 } else { classic }
    }

    /// The bytes of a message to this player from a caller who names no cell.
    /// In the cell form what is of a cell is of the character's one. Nothing is
    /// sent while the client does not have that cell.
    pub(super) fn bytes_of(&mut self, message: &Message<'_>) -> Option<Vec<u8>> {
        match self.switched_cells() {
            Some(cells) if of_a_cell(message) => cells.notice(cells.home()?, message.clone()),
            _ => Some(message.to_bytes()),
        }
    }
}
