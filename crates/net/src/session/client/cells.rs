//! The cells of this player's set, in a session with several active cells.
//!
//! Every session starts in the classic form. The host turns the cell form on
//! with the first `Message::CellActivate`. Until an install ends it, the client
//! takes its snapshots from here and not from `Received`. Prediction and the
//! presentations ask `Session::authority`, `Session::commands_of` and
//! `Session::level_here`, which answer in both forms.
//!
//! **The stages of a cell.** `Message::CellPrepare` names a cell that the
//! player may need. The caller loads it (`ClientEvent::NeedCell`) and returns
//! its level (`Client::provide_cell`). `Message::CellActivate` begins a stay of
//! the cell in the player's set. The cell's keyframe follows in parts, which
//! are joined in any stage, also before the level is there. When the client has
//! the level, a snapshot, and (if the caller draws cells) the scene, it tells
//! the host with `Message::CellLoaded`. `Message::CellDeactivate` ends the stay
//! and removes the cell at once.
//!
//! **Rebuilding.** With `RebaseOn::Thread` each cell has at most one snapshot
//! being rebuilt on a thread and a short list of snapshots that wait. No frame
//! waits for them. Keyframes have a thread of their own, so the keyframe of a
//! new cell does not delay the cell with the player's character.
//!
//! **The authority** is the newest snapshot that has the player's body. The
//! cells arrive one without the other, so after a crossing there can be a time
//! in which the newest snapshot of no cell has the body. The last authority
//! then stays until the other cell arrives.
//!
//! **What a host can do to a client.** A tick far after every known one is
//! refused, because the clocks would follow it. A set has at most `MAX_CELLS`
//! cells, and a cell at most `MAX_WHOLES` snapshots that wait, which have at
//! most `MAX_WAITING` bytes. Everything else
//! that a host sends is dropped and counted, or ends the session.

use std::collections::VecDeque;
use std::sync::Arc;

use sim::action::Action;
use sim::{
    Announcement, CellFrame, CellId, Level, Opening, Portal, Presented, RigidXform, Seat, Snapshot,
    TickInput, TickRate,
};

use super::super::cells_msg::{
    CellAction, CellActivate, CellCommands, CellConfirm, CellDeactivate, CellJoin, CellLoaded,
    CellNotice, CellPrepare, Cells, MAX_CELLS, UniversePart, of_universe,
};
use super::super::crossings::ClientCrossings;
use super::super::doorways::{Doorways, REST, Room};
use super::super::drawn::{self, Tracks};
use super::super::msg::{CommandRun, Commands, Message, Payload};
use super::super::parts::{Assembly, CellPart, MAX_PARTS, PART};
use super::super::spots::{Framed, FramesAhead, Joints, Spot, moved};
use super::openings::{Openings, openings};
use super::pictures::{CellPicture, Known, Pictures};
use super::{
    Client, ClientEvent, ClientStats, Failure, Kept, Memory, REBUILDS, RebaseOn, Session, State,
    confirmed_mask, keep_commands, lost_for_good, seat_commands_at, tick_at, time_us,
};
use crate::NetTime;
use crate::codec::{
    Begun, CELL_RING, CellRebuilt, Check, ClientRing, CodecError, FrameHeader, Rebuilt,
    rebuild_state,
};
use crate::handshake::Refusal;
use crate::wire::frame;
#[cfg(feature = "probes")]
use crate::worker::PendingSignal;
use crate::worker::{Queued, Worker};

/// The latest tick that a client believes, 278 years after the first one. The
/// clocks count microseconds in 64 bits, so later ticks would overflow.
pub(super) const MAX_TICK: u64 = 1 << 40;
/// How many ticks after the newest known one a message can be: one minute. A
/// connection that is silent for so long has ended.
const AHEAD: u64 = 7_500;
/// A datagram that waited longer than this in the host says nothing about the
/// way to the host.
const MOST_SINCE_US: u64 = 10_000_000;
/// The most snapshots of one cell that wait to be rebuilt.
const MAX_WHOLES: usize = 8;
/// The most bytes of them. The longest snapshot has as many.
const MAX_WAITING: usize = MAX_PARTS * PART;
/// How often a client that does not play repeats what it has. A lost frame
/// would otherwise leave the host without the news.
const REPEAT_US: u64 = 250_000;

/// Keyframes are rebuilt here, and the changes on `REBUILDS`.
static KEYFRAMES: Worker = Worker::new("net keyframe");

/// The snapshots before and after a time (`Session::draw`).
type Around = (Option<Arc<Snapshot>>, Option<Arc<Snapshot>>, u64);

/// How far a cell of the player's set is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage {
    /// The player may need the cell. It is not in the set yet.
    Preparing,
    /// The cell is in the set. Its level, its scene or its first snapshot is
    /// not here yet.
    Receiving,
    /// The client told the host that it loaded the cell.
    Ready,
}

/// A cell of the player's set, for the caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellView {
    pub cell: CellId,
    /// The stay of the cell in the set, unless the cell is only prepared.
    pub epoch: Option<u16>,
    pub stage: Stage,
    /// A character waits for the cell.
    pub urgent: bool,
    /// The tick of the newest snapshot.
    pub newest: Option<u64>,
}

/// A snapshot of a cell that a client rebuilt (`Client::take_cell_audit`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellAudit {
    pub cell: CellId,
    pub epoch: u16,
    pub tick: u64,
    pub check: Check,
}

/// A snapshot that is here with all its bytes, and not rebuilt.
#[derive(Debug, Clone)]
struct Whole {
    header: FrameHeader,
    /// It came over the reliable channel, and the host does not send it again.
    reliable: bool,
    bytes: Arc<[u8]>,
}

/// What rebuilds a snapshot, on any thread.
#[derive(Debug, Clone)]
struct Work {
    cell: CellId,
    whole: Whole,
    base: Option<CellRebuilt>,
    /// The seat commands of the base.
    commands: TickInput,
    /// The crafts of the cell as the client knows them until then.
    tracks: Arc<Tracks>,
}

type Made = Result<(CellRebuilt, TickInput, Tracks), CodecError>;

/// A snapshot that nobody can rebuild.
const WRONG: CodecError = CodecError::Invalid {
    what: "snapshot of a cell",
    at: 0,
};

impl Work {
    fn run(&self) -> Made {
        let header = &self.whole.header;
        let payload =
            Payload::read_cell(header.epoch, header.tick, &self.whole.bytes).map_err(|_| WRONG)?;
        let behind = payload.read_all(&self.commands).map_err(|_| WRONG)?;
        let (commands, waiting, places) = behind;
        let places = drawn::read(places).map_err(|_| WRONG)?;
        let base = self.base.as_ref();
        let mut rebuilt = rebuild_state(self.cell.0, header, payload.packed, base, &waiting)?;
        let tracks = (self.tracks.follow(&mut rebuilt, base, &places)).map_err(|_| WRONG)?;
        Ok((rebuilt, commands, tracks))
    }
}

#[derive(Debug)]
struct Running {
    thread: Queued<Made>,
    whole: Whole,
}

/// One stay of a cell in the player's set.
pub(super) struct Stay {
    pub(super) epoch: u16,
    /// The tick of the activation. Nothing of this stay is older.
    since: u64,
    /// The cell's frame in the activation. Each snapshot has its own.
    frame: CellFrame,
    /// The cell's portals at rest (`Portal::at_rest`).
    pub(super) portals: Vec<Portal>,
    /// The host's level, until the client's is compared with it.
    announced: Option<Box<Announcement>>,
    pub(super) ring: ClientRing<CellRebuilt>,
    /// The seat commands of the snapshots in `ring`.
    pub(super) commands: VecDeque<(u64, TickInput)>,
    tracks: Arc<Tracks>,
    join: CellJoin,
    parts: Assembly<u64>,
    /// The classic snapshots of the cell still count (`Session::adopt`).
    adopting: bool,
    running: Option<Running>,
    waiting: VecDeque<Whole>,
    /// Changes in a row whose base is not in `ring`.
    unbased: u32,
    /// The client needs a keyframe. It asks with each frame until one is here.
    lost: bool,
    /// A snapshot came over the reliable channel since the last `CellLoaded`.
    /// The host does not listen to that message while it still sends one, so
    /// the client repeats it after each.
    owes_loaded: bool,
    told_loaded: bool,
}

impl Stay {
    fn new(told: CellActivate) -> Stay {
        Stay {
            epoch: told.epoch,
            since: told.tick,
            frame: told.frame,
            portals: told.portals,
            announced: told.level.map(Box::new).filter(|_| !told.adopt),
            ring: ClientRing::new(told.epoch, CELL_RING),
            commands: VecDeque::new(),
            tracks: Arc::default(),
            join: CellJoin::new(told.epoch),
            parts: Assembly::default(),
            adopting: told.adopt,
            running: None,
            waiting: VecDeque::new(),
            unbased: 0,
            lost: false,
            owes_loaded: false,
            told_loaded: told.adopt,
        }
    }

    /// Takes a snapshot of `tick` that is whole here. A keyframe makes
    /// everything that waits before it useless. Of the changes that came in
    /// datagrams only the newest waits.
    fn take(&mut self, tick: u64, bytes: Arc<[u8]>, reliable: bool, stats: &mut ClientStats) {
        let Ok(payload) = Payload::read_cell(self.epoch, tick, &bytes) else {
            stats.malformed += 1;
            return;
        };
        let header = payload.header;
        let whole = Whole {
            header,
            reliable,
            bytes,
        };
        if header.baseline.is_none() {
            self.waiting.clear();
        } else if !reliable
            && let Some(other) = self.waiting.iter_mut().find(|other| !other.reliable)
        {
            if other.header.tick < tick {
                *other = whole;
            }
            return;
        }
        let fits = self.waiting_bytes() + whole.bytes.len() <= MAX_WAITING;
        if fits && self.waiting.len() < MAX_WHOLES {
            self.waiting.push_back(whole);
        } else {
            stats.malformed += 1;
            self.lost = true;
        }
    }

    fn waiting_bytes(&self) -> usize {
        self.waiting.iter().map(|whole| whole.bytes.len()).sum()
    }

    /// What rebuilds `whole`, or nothing when its snapshot is in `ring`.
    fn work(&mut self, cell: CellId, whole: &Whole) -> Result<Option<Work>, CodecError> {
        let Begun::New { header, base, .. } = self.ring.begin(whole.header, &[])? else {
            return Ok(None);
        };
        let commands = match header.baseline {
            None => TickInput::default(),
            Some(tick) => seat_commands_at(&self.commands, tick)
                .cloned()
                .ok_or(CodecError::NoBaseline { tick })?,
        };
        Ok(Some(Work {
            cell,
            whole: whole.clone(),
            base,
            commands,
            tracks: self.tracks.clone(),
        }))
    }

    /// The next snapshot that is rebuilt, if one is. Starts to rebuild those
    /// that wait, one after the other, because each can be the base of the
    /// next.
    fn next(&mut self, cell: CellId, on: RebaseOn) -> Option<(Whole, Made)> {
        loop {
            if let Some(running) = &mut self.running {
                if !running.thread.is_finished() {
                    return None;
                }
                let Running { thread, whole } = self.running.take()?;
                // The bytes of a job that panicked would panic here too.
                return Some((whole, thread.wait().unwrap_or(Err(WRONG))));
            }
            let whole = self.waiting.pop_front()?;
            let work = match self.work(cell, &whole) {
                Ok(Some(work)) => work,
                Ok(None) => {
                    self.owes_loaded |= whole.reliable;
                    continue;
                }
                Err(error) => return Some((whole, Err(error))),
            };
            if on == RebaseOn::Thread {
                let worker = match whole.header.baseline {
                    None => &KEYFRAMES,
                    Some(_) => &REBUILDS,
                };
                let given = work.clone();
                if let Some(thread) = worker.run(move || given.run()) {
                    self.running = Some(Running { thread, whole });
                    continue;
                }
            }
            let made = work.run();
            return Some((whole, made));
        }
    }

    /// Keeps a snapshot that was rebuilt, or finds out whether the client
    /// needs a keyframe. Returns the snapshot's check.
    fn keep(&mut self, whole: &Whole, made: Made, stats: &mut ClientStats) -> Option<Check> {
        let header = &whole.header;
        let kept = made.and_then(|(rebuilt, commands, tracks)| {
            let check = self.ring.keep_cell(rebuilt)?.state.check;
            keep_commands(&mut self.commands, header.tick, commands);
            self.tracks = Arc::new(tracks);
            Ok(check)
        });
        match kept {
            Ok(check) => {
                let is_keyframe = header.baseline.is_none();
                stats.rebuilt += 1;
                stats.keyframes += u64::from(is_keyframe);
                self.unbased = 0;
                self.lost &= !is_keyframe;
                self.owes_loaded |= whole.reliable;
                Some(check)
            }
            Err(error) => {
                self.lost |= match Failure::count(stats, error, Some(self.frame.id)) {
                    Failure::Wrong => true,
                    Failure::Unbased(base) => {
                        lost_for_good(&self.ring, &mut self.unbased, base) || whole.reliable
                    }
                    Failure::Other => false,
                };
                None
            }
        }
    }

    /// What the client tells the host of this cell. Nothing while the first
    /// keyframe or a new one is on its way through the client.
    fn confirm(&self) -> Option<CellConfirm> {
        let is_keyframe = |whole: &Whole| whole.header.baseline.is_none();
        let running = self.running.iter().map(|running| &running.whole);
        let comes = running.chain(&self.waiting).any(is_keyframe);
        let tick = match self.lost {
            true if comes => return None,
            true => None,
            false => Some(self.ring.newest()?.state.tick),
        };
        Some(CellConfirm {
            cell: self.frame.id,
            epoch: self.epoch,
            tick,
            mask: confirmed_mask(&self.ring, tick),
        })
    }
}

/// A cell that the host named.
pub(super) struct Record {
    pub(super) cell: CellId,
    urgent: bool,
    /// The level that the caller loaded, or why it has none.
    loaded: Option<Result<Level, String>>,
    /// The caller can draw the cell.
    scene: bool,
    pub(super) stay: Option<Stay>,
}

impl Record {
    fn new(cell: CellId) -> Record {
        Record {
            cell,
            urgent: false,
            loaded: None,
            scene: false,
            stay: None,
        }
    }

    /// The cell's level, once it is known to be the host's.
    pub(super) fn level(&self) -> Option<&Level> {
        let compared = (self.stay.as_ref()).is_some_and(|stay| stay.announced.is_none());
        let level = self.loaded.as_ref()?.as_ref().ok();
        level.filter(|_| compared)
    }

    fn view(&self) -> CellView {
        CellView {
            cell: self.cell,
            epoch: self.stay.as_ref().map(|stay| stay.epoch),
            stage: match &self.stay {
                None => Stage::Preparing,
                Some(stay) if stay.told_loaded => Stage::Ready,
                Some(_) => Stage::Receiving,
            },
            urgent: self.urgent,
            newest: (self.stay.as_ref()).and_then(|stay| Some(stay.ring.newest()?.state.tick)),
        }
    }
}

/// The newest snapshot with the player's body (`Session::authority`).
struct Home {
    cell: CellId,
    made: CellRebuilt,
    commands: TickInput,
}

/// The cells of the player's set, and what the host says of the whole session.
#[derive(Default)]
pub(super) struct CellSet {
    /// The host turned the cell form on. Before that, cells can only be
    /// prepared.
    active: bool,
    records: Vec<Record>,
    pub(super) crossings: ClientCrossings,
    /// The ways through the openings between two cells of the set.
    joints: Joints,
    /// The host's word on the whole session in the newest datagram.
    pub(super) universe: UniversePart,
    home: Option<Home>,
    /// The tick at which the host holds its world, until it is shown.
    hold: Option<u64>,
    /// Goes up with everything that the client can confirm.
    news: u64,
    /// When a client that does not play told the news last.
    told_at: Option<NetTime>,
    /// The newest tick that the host named.
    newest: u64,
    /// The newest tick that the clocks know.
    sampled: Option<u64>,
    /// Something came since `Session::follow_cells`.
    changed: bool,
    pub(super) pictures: Pictures,
    /// The doorways out of the cell that is shown, at the time of `pictures`.
    openings: Openings,
    /// The picture that the caller got last (`Kept::rebuilt`), if it is in the
    /// frame that is shown now.
    given: Option<[Arc<Snapshot>; 2]>,
    /// The frame of the cell that the session was in before the cell form.
    /// What was made in the classic form is in it.
    adopted: Spot,
    /// The probes let the pieces of this cell get lost
    /// (`Client::lose_cell`).
    #[cfg(feature = "probes")]
    lost: Option<CellId>,
}

/// The snapshots of the cells in the set.
fn rings(records: &[Record]) -> Vec<(CellId, &ClientRing<CellRebuilt>)> {
    (records.iter())
        .filter_map(|record| Some((record.cell, &record.stay.as_ref()?.ring)))
        .collect()
}

impl CellSet {
    /// Whether the client believes a tick that the host names. A first tick
    /// can be any one.
    fn believes(&self, tick: u64) -> bool {
        tick <= MAX_TICK && (self.newest == 0 || tick <= self.newest + AHEAD)
    }

    pub(super) fn record(&self, cell: CellId) -> Option<&Record> {
        self.records.iter().find(|record| record.cell == cell)
    }

    pub(super) fn stay(&self, cell: CellId) -> Option<&Stay> {
        self.record(cell)?.stay.as_ref()
    }

    fn epoch(&self, cell: CellId) -> Option<u16> {
        Some(self.stay(cell)?.epoch)
    }

    fn stay_mut(&mut self, cell: CellId, epoch: u16) -> Option<&mut Stay> {
        let record = self.records.iter_mut().find(|record| record.cell == cell)?;
        record.stay.as_mut().filter(|stay| stay.epoch == epoch)
    }

    /// The record of `cell`, a new one if the client has none. None when the
    /// set is full.
    fn record_or_new(&mut self, cell: CellId) -> Option<&mut Record> {
        let at = match self.records.iter().position(|record| record.cell == cell) {
            Some(at) => at,
            None if self.records.len() < MAX_CELLS => {
                self.records.push(Record::new(cell));
                self.records.len() - 1
            }
            None => return None,
        };
        Some(&mut self.records[at])
    }

    /// The cell with the player's body.
    pub(super) fn home(&self) -> Option<CellId> {
        self.home.as_ref().map(|home| home.cell)
    }

    fn adopting(&self) -> bool {
        let mut stays = self
            .records
            .iter()
            .filter_map(|record| record.stay.as_ref());
        stays.any(|stay| stay.adopting)
    }

    /// Finds the newest snapshot that has the player's body, and returns
    /// whether it is another one than before.
    fn find_home(&mut self, seat: Seat) -> bool {
        let newest = |record: &Record| {
            let newest = record.stay.as_ref()?.ring.newest()?;
            Some((record.cell, newest.snapshot.clone()))
        };
        let all: Vec<(CellId, Arc<Snapshot>)> = self.records.iter().filter_map(newest).collect();
        let with_body = all.iter().filter_map(|(cell, snapshot)| {
            let body = snapshot.body(seat)?;
            // The own character of a player who controls a companion can be in
            // another cell than the companion.
            let acts = snapshot.seat_of(body) == Some(seat);
            Some((acts, snapshot.tick, *cell))
        });
        let found = match with_body.max() {
            Some((_, _, cell)) => Some(cell),
            None => {
                let home = self.home.as_ref();
                let body = home.and_then(|home| home.made.snapshot.body(seat));
                if body.is_some_and(|body| self.crossings.waits(body.id) || self.is_behind()) {
                    return false;
                }
                let last = self
                    .home()
                    .filter(|cell| all.iter().any(|(other, _)| other == cell));
                last.or_else(|| all.iter().map(|(cell, _)| *cell).min())
            }
        };
        let Some((cell, stay)) = found.and_then(|cell| Some((cell, self.stay(cell)?))) else {
            return false;
        };
        let Some(made) = stay.ring.newest() else {
            return false;
        };
        let tick = made.state.tick;
        let is_new = (self.home.as_ref())
            .is_none_or(|home| home.cell != cell || home.made.state.tick != tick);
        if is_new {
            let commands = seat_commands_at(&stay.commands, tick);
            self.home = Some(Home {
                cell,
                commands: commands.map_or_else(TickInput::default, TickInput::clone),
                made: made.clone(),
            });
        }
        is_new
    }

    /// Whether a loaded cell has no snapshot yet of the newest tick of the cell
    /// that had the player's body. The body can be there when it is gone from
    /// its cell. The list of crossings does not always say so in time, because
    /// it does not come with a reliable snapshot.
    fn is_behind(&self) -> bool {
        let newest = |stay: &Stay| Some(stay.ring.newest()?.state.tick);
        let gone = self.home().and_then(|cell| newest(self.stay(cell)?));
        let mut stays = self
            .records
            .iter()
            .filter_map(|record| record.stay.as_ref());
        stays.any(|stay| stay.told_loaded && newest(stay).is_some_and(|tick| Some(tick) < gone))
    }

    /// Applies the crossings that the snapshots allow. `drawn` is the oldest
    /// tick that is still drawn.
    fn advance(&mut self, drawn: u64) {
        let before = self.crossings.confirmed();
        self.crossings.advance(&rings(&self.records), drawn);
        self.news += u64::from(self.crossings.confirmed() != before);
    }

    /// Moves the pictures on to the time `us` (`Pictures::draw`). `kept` gets
    /// those of the cell that is shown, in the frame `view`.
    fn draw(&mut self, rate: TickRate, us: i64, view: Spot, kept: Option<&mut Kept>) {
        let known = Known {
            rate,
            rings: rings(&self.records),
            crossings: &self.crossings,
            joints: &self.joints,
        };
        self.pictures.draw(&known, self.news, us, view);
        self.openings = openings(&self.records, &known, us, view);
        let (Some(kept), Some(ends)) = (kept, self.pictures.of(view)) else {
            return;
        };
        let ends = ends.map(Arc::clone);
        let given = self.given.replace(ends.clone());
        let next = ends[0].tick;
        match &given {
            Some([_, last]) => (kept.rebuilt).extend(known.between(view, last.tick, next)),
            // A caller that begins with this picture also needs the tick
            // before it, because it can draw a little earlier.
            None => kept.rebuilt.extend(known.before(view, next)),
        }
        for (at, end) in ends.iter().enumerate() {
            let mut had = given.iter().flatten().chain(&ends[..at]);
            if !had.any(|had| Arc::ptr_eq(had, end)) {
                kept.rebuilt.push(end.clone());
            }
        }
    }

    /// `spot`, or the frame of the first cell for what was made in the classic
    /// form.
    fn known_spot(&self, spot: Spot) -> Spot {
        match spot.cell {
            Some(_) => spot,
            None => self.adopted,
        }
    }

    /// The messages that tell the host which cells are loaded.
    fn loaded(&mut self, needs_scene: bool) -> Vec<CellLoaded> {
        let mut told = Vec::new();
        for record in &mut self.records {
            let is_here = record.level().is_some() && (record.scene || !needs_scene);
            let Some(stay) = record.stay.as_mut().filter(|_| is_here) else {
                continue;
            };
            let Some(newest) = stay.ring.newest().filter(|_| stay.owes_loaded) else {
                continue;
            };
            told.push(CellLoaded {
                cell: record.cell,
                epoch: stay.epoch,
                tick: newest.state.tick,
                check: newest.state.check,
            });
            stay.owes_loaded = false;
            stay.told_loaded = true;
        }
        told
    }

    /// When the client repeats what it has, if it does not play.
    fn repeats_at(&self) -> Option<NetTime> {
        self.told_at.map(|told| told.plus(REPEAT_US))
    }

    /// What the cells hold.
    pub(super) fn memory(&self) -> Memory {
        let stays = self
            .records
            .iter()
            .filter_map(|record| record.stay.as_ref());
        stays.fold(Memory::default(), |sum, stay| Memory {
            ring: sum.ring + stay.ring.len(),
            seat_commands: sum.seat_commands + stay.commands.len(),
            reassembly: sum.reassembly + stay.join.joining(),
            held_bytes: sum.held_bytes + stay.parts.held() + stay.waiting_bytes(),
            ..sum
        })
    }

    /// The snapshots that a thread rebuilds.
    fn running(&self) -> impl Iterator<Item = &Running> {
        let stays = self.records.iter().flat_map(|record| &record.stay);
        stays.flat_map(|stay| &stay.running)
    }

    /// Whether a snapshot waits for `Client::work_cells`.
    fn is_ready(&self) -> bool {
        self.running().any(|running| running.thread.is_ready())
    }

    #[cfg(feature = "probes")]
    pub(super) fn pending(&self) -> impl Iterator<Item = PendingSignal> {
        self.running().map(|running| running.thread.pending())
    }
}

impl Session {
    /// The cells of the player's set, in the cell form.
    pub(super) fn cells(&self) -> Option<&CellSet> {
        self.cells.as_deref().filter(|set| set.active)
    }

    fn cells_mut(&mut self) -> Option<&mut CellSet> {
        self.cells.as_deref_mut().filter(|set| set.active)
    }

    /// Whether an honest host could hold its world at `tick`, or go on from it.
    pub(super) fn believes(&self, tick: u64) -> bool {
        match self.cells() {
            Some(set) => set.believes(tick),
            None => tick <= MAX_TICK,
        }
    }

    /// The host's newest snapshot of the cell with the player's body. In the
    /// classic form there is only that cell.
    pub(super) fn authority(&self) -> Option<&Arc<Snapshot>> {
        match self.cells() {
            Some(set) => set.home.as_ref().map(|home| &home.made.shown),
            None => self.bases.ring.newest().map(|newest| &newest.snapshot),
        }
    }

    /// The frame that the places of the authority are in.
    pub(super) fn authority_spot(&self) -> Spot {
        let home = self.cells().and_then(|set| set.home.as_ref());
        home.map_or(Spot::default(), |home| Spot::of(&home.made.frame))
    }

    /// The frame that everything is shown in.
    pub(super) fn view(&self) -> Spot {
        let spot = match &self.play {
            Some(play) => play.view,
            None => self.authority_spot(),
        };
        self.cells().map_or(spot, |set| set.known_spot(spot))
    }

    /// Whether the two frames are the same.
    pub(super) fn is_same_spot(&self, a: Spot, b: Spot) -> bool {
        let is_same = |set: &CellSet| set.known_spot(a) == set.known_spot(b);
        a == b || self.cells().is_some_and(is_same)
    }

    /// The way from the frame `from` to the frame `to` at `tick`.
    pub(super) fn way(&self, from: Spot, to: Spot, tick: u64) -> Option<RigidXform> {
        if from == to {
            return Some(RigidXform::IDENTITY);
        }
        let set = self.cells()?;
        let [from, to] = [from, to].map(|spot| set.known_spot(spot));
        FramesAhead::of(self.rate, &rings(&set.records), &set.joints).way(from, to, tick)
    }

    /// Shows everything in the frame `spot` from now on, and converts what is
    /// shown. Returns whether the way there was known. If not, `predicted` is
    /// still in the frame from before.
    pub(super) fn look_from(&mut self, spot: Spot) -> bool {
        let Some(play) = &self.play else {
            return true;
        };
        let (was, predicted) = (play.view, &play.predicted);
        let is_same = self.is_same_spot(was, spot);
        let convert = |end: &Arc<Snapshot>| Some(moved(end, self.way(was, spot, end.tick)?));
        let mut shown = None;
        let mut kept_ticks = Vec::new();
        let mut way = None;
        if !is_same {
            let ends = [predicted.previous_shared(), predicted.current_shared()].map(convert);
            if let [Some(previous), Some(current)] = ends {
                shown = Some(Presented::between(previous, current, predicted.alpha()));
            }
            let kept = self.kept.iter().flat_map(|kept| &kept.predicted);
            kept_ticks = kept.filter_map(convert).collect();
            way = self.way(was, spot, predicted.current().tick);
        }
        let Some(play) = &mut self.play else {
            return true;
        };
        play.view = spot;
        if is_same {
            return true;
        }
        // The pictures of the host's snapshots are made again.
        play.remote_pair = (u64::MAX, u64::MAX, 0);
        if let Some(set) = &mut self.cells {
            set.given = None;
        }
        if let Some(kept) = &mut self.kept {
            let ends = shown.iter();
            let ends = ends.flat_map(|shown| [shown.previous_shared(), shown.current_shared()]);
            kept.predicted = ends.cloned().chain(kept_ticks).collect();
            kept.rebuilt.clear();
            kept.drop_earlier = true;
            if let Some(moved) = way.and_then(|way| kept.moved.then(way)) {
                kept.moved = moved;
            }
        }
        let is_known = shown.is_some();
        if let Some(shown) = shown {
            play.predicted = shown;
        }
        is_known
    }

    /// The snapshots of `made` in the frame that is shown, without those whose
    /// way there is not known.
    pub(super) fn in_view(&self, made: Vec<Framed>) -> Vec<Arc<Snapshot>> {
        let Some(view) = self.play.as_ref().map(|play| play.view) else {
            return Vec::new();
        };
        let shown = |one: Framed| match one.spot == view {
            true => Some(one.snapshot),
            false => {
                let way = self.way(one.spot, view, one.snapshot.tick)?;
                Some(moved(&one.snapshot, way))
            }
        };
        made.into_iter().filter_map(shown).collect()
    }

    /// The doorways around the player's body, for a rewind from the authority.
    /// None in the classic form.
    pub(super) fn doorways(&self) -> Option<Box<Doorways>> {
        let set = self.cells()?;
        let home = set.home.as_ref()?;
        let room = |record: &Record| {
            let stay = record.stay.as_ref()?;
            let newest = stay.ring.newest()?;
            let is_home = record.cell == home.cell;
            if !is_home && !stay.told_loaded {
                return None;
            }
            let is_open = |portal: &&Portal| set.universe.gates.contains(&portal.spec.id);
            Some(Room {
                spot: Spot::of(&newest.frame),
                made: if is_home { &home.made } else { newest }.clone(),
                level: record.level()?.clone(),
                gates: stay.portals.iter().filter(is_open).cloned().collect(),
                left: None,
            })
        };
        let rooms: Vec<Room> = set.records.iter().filter_map(room).collect();
        let is_home = |room: &Room| room.spot.cell == Some(home.cell);
        let here = rooms.iter().position(is_home)?;
        let own = super::own_id(&home.made.snapshot, self.seat);
        let crossed = own.and_then(|own| set.crossings.last(own, home.made.state.tick));
        Some(Box::new(Doorways {
            own,
            ahead: FramesAhead::of(self.rate, &rings(&set.records), &set.joints),
            rooms,
            here,
            rests_until: crossed.map_or(0, |tick| tick + REST),
            rules: self.rules.clone(),
            spares: Vec::new(),
        }))
    }

    /// The seat commands of the authority snapshot of `tick`.
    pub(super) fn commands_of(&self, tick: u64) -> Option<&TickInput> {
        match self.cells() {
            Some(set) => (set.home.as_ref())
                .filter(|home| home.made.state.tick == tick)
                .map(|home| &home.commands),
            None => seat_commands_at(&self.bases.seat_commands, tick),
        }
    }

    /// The level of the cell with the player's body.
    pub(super) fn level_here(&self) -> Option<&Level> {
        match self.cells() {
            Some(set) => set.record(set.home()?)?.level(),
            None => self.level.as_ref(),
        }
    }

    /// Whether the client can begin to play. In the cell form the host takes the
    /// player's actions only once it knows that the cell is loaded here.
    pub(super) fn can_start(&self) -> bool {
        let is_ready = |set: &CellSet| {
            let home = set.home().and_then(|cell| set.stay(cell));
            home.is_some_and(|stay| stay.told_loaded)
        };
        let waits = self.install.is_some() || self.wanted.is_some();
        self.play.is_none() && !waits && self.cells().is_none_or(is_ready)
    }

    /// What is drawn at the time `us` of the cell that is shown: the host's
    /// snapshots before and after it, and a number that goes up when the
    /// picture between the same two ticks changes.
    pub(super) fn draw(&mut self, us: i64) -> Around {
        let tick = tick_at(self.rate, us);
        let view = self.view();
        let Some(set) = self.cells.as_deref_mut().filter(|set| set.active) else {
            let (before, after) = self.bases.ring.around(tick);
            let snapshot = |made: Option<&Rebuilt>| made.map(|made| made.snapshot.clone());
            return (snapshot(before), snapshot(after), 0);
        };
        set.draw(self.rate, us, view, self.kept.as_mut());
        let version = set.pictures.version;
        let Some([before, after]) = set.pictures.of(view) else {
            return (None, None, version);
        };
        let before = Some(before.clone()).filter(|before| before.tick <= tick);
        let after = Some(after.clone()).filter(|after| after.tick > tick);
        (before, after, version)
    }

    /// Draws the newest tick of the cells, for a client in lockstep with its
    /// host.
    pub(super) fn draw_newest(&mut self) {
        if let Some(tick) = self.cells().map(|set| set.newest) {
            self.look_from(self.authority_spot());
            self.draw(time_us(self.rate, tick));
        }
    }

    /// The cells besides the one that is shown, as they are drawn.
    pub(super) fn other_pictures(&self) -> &[CellPicture] {
        self.cells().map_or(&[], |set| &set.pictures.others)
    }

    /// The doorways out of the cell that is shown: those that are open, and those that are shut.
    pub(super) fn openings(&self) -> [&[Opening]; 2] {
        self.cells()
            .map_or([&[]; 2], |set| [&set.openings.open, &set.openings.shut])
    }

    /// Rises with everything that the client can confirm to the host. In the
    /// classic form it is the tick of the newest snapshot.
    pub(super) fn news(&self) -> Option<u64> {
        match self.cells() {
            Some(set) => Some(set.news),
            None => self.bases.ring.newest().map(|newest| newest.tick),
        }
    }

    /// The frame that sends `run` and confirms what the client has.
    pub(super) fn commands_frame(&self, run: CommandRun) -> (u8, Vec<u8>) {
        let mut payload = Vec::with_capacity(16 + 4 * run.len());
        let Some(set) = self.cells() else {
            let ring = &self.bases.ring;
            let confirmed = ring.newest().map(|newest| newest.tick);
            let mut commands = Commands::new(self.epoch, confirmed);
            commands.confirmed_mask = confirmed_mask(ring, confirmed);
            *commands = run;
            commands.encode(&mut payload);
            return (frame::COMMANDS, payload);
        };
        let stays = set.records.iter().filter_map(|record| record.stay.as_ref());
        let commands = CellCommands {
            crossings: set.crossings.confirmed(),
            confirms: stays.filter_map(Stay::confirm).collect(),
            cell: self.view().cell.unwrap_or(CellId::ROOT),
            run,
        };
        commands.put(&mut payload);
        (frame::CELL_COMMANDS, payload)
    }

    /// Whether a client that does not play has something to tell the host. In
    /// the cell form it repeats the last news.
    pub(super) fn has_idle_news(&self, now: NetTime) -> bool {
        let repeats = self.cells().and_then(CellSet::repeats_at);
        self.news() > self.confirmed_sent || repeats.is_some_and(|at| now >= at)
    }

    /// The client told its news while it did not play.
    pub(super) fn told_idle_news(&mut self, now: NetTime) {
        self.confirmed_sent = self.news();
        if let Some(set) = self.cells_mut() {
            set.told_at = Some(now);
        }
    }

    /// When `Client::poll_transmit` has something to do for the cells.
    pub(super) fn cells_deadline(&self, playing: bool) -> Option<NetTime> {
        let set = self.cells()?;
        if set.is_ready() {
            return Some(NetTime(0));
        }
        set.repeats_at().filter(|_| !playing)
    }

    /// The message that asks the host for `action`. In the cell form only an
    /// action for the whole universe goes without a cell. None when the
    /// player's character is in no cell.
    pub(super) fn asks(&self, action: Action) -> Option<Message<'static>> {
        let Some(set) = self.cells().filter(|_| !of_universe(&action)) else {
            return Some(Message::Action(action));
        };
        let cell = self.view().cell?;
        let stay = set.stay(cell)?;
        let newest = stay.ring.newest().map(|made| &*made.snapshot);
        let asked = CellAction::new(cell, stay.epoch, action, newest);
        Some(Message::CellAction(asked))
    }

    /// Ends the cell form. The client plays in the classic form again.
    pub(super) fn end_cell_form(&mut self) {
        if self.cells.take().is_some_and(|set| set.active) {
            self.confirmed_sent = None;
        }
    }

    /// Whether the classic snapshots that still come count for nothing.
    pub(super) fn is_past_classic(&self) -> bool {
        self.cells().is_some_and(|set| !set.adopting())
    }

    /// Takes the classic snapshots after `after` as snapshots of the cell that
    /// the client played in before the cell form.
    pub(super) fn adopt(&mut self, after: u64) {
        let Some(set) = self.cells.as_deref_mut() else {
            return;
        };
        let mut stays = set
            .records
            .iter_mut()
            .filter_map(|record| record.stay.as_mut());
        let Some(stay) = stays.find(|stay| stay.adopting) else {
            return;
        };
        let had = stay.ring.newest().map_or(0, |newest| newest.state.tick);
        for made in self.bases.ring.after(after.max(had)) {
            let commands = seat_commands_at(&self.bases.seat_commands, made.tick);
            let adopted = CellRebuilt::adopted(made, stay.frame, stay.ring.newest());
            if let Some(commands) = commands
                && stay.ring.keep(adopted).is_ok()
            {
                let steps = stay.frame.moved_steps;
                stay.tracks = Arc::new(Tracks::of(&made.snapshot, steps));
                keep_commands(&mut stay.commands, made.tick, commands.clone());
                set.news += 1;
                set.newest = set.newest.max(made.tick);
                set.changed = true;
            }
        }
    }

    /// Takes the host's word that a cell is in the player's set now, or its new
    /// portals. Returns whether an honest host could say so.
    fn activate(&mut self, now: NetTime, told: CellActivate) -> bool {
        let (cell, adopt, tick) = (told.cell, told.adopt, told.tick);
        let spot = Spot::of(&told.frame);
        let drawn = self.drawn_tick(now);
        let level = self.level.clone();
        let set = self.cells.get_or_insert_default();
        let fits = told.frame.id == cell && set.believes(tick) && !(adopt && set.active);
        if fits {
            set.joints.learn(&told.portals);
        }
        let Some(record) = set.record_or_new(cell).filter(|_| fits) else {
            return false;
        };
        if let Some(stay) = &mut record.stay
            && told.only_portals(Some(stay.epoch))
        {
            stay.portals = told.portals;
            return true;
        }
        record.stay = Some(Stay::new(told));
        if adopt {
            record.loaded = level.map(Ok);
            record.scene = true;
            set.adopted = spot;
        }
        set.newest = set.newest.max(tick);
        set.news += 1;
        set.changed = true;
        if !std::mem::replace(&mut set.active, true) {
            self.confirmed_sent = None;
        }
        if adopt {
            let ring = &self.bases.ring;
            let first = ring.around(drawn).0.or(ring.newest());
            let after = first.map_or(0, |first| first.tick.saturating_sub(1));
            self.adopt(after);
        }
        true
    }

    /// The oldest tick that is still drawn.
    fn drawn_tick(&self, now: NetTime) -> u64 {
        match &self.play {
            Some(play) if play.started => tick_at(self.rate, self.clocks.remote_at(now)),
            _ => u64::MAX,
        }
    }

    /// Removes a cell from the set, and what the client did not send yet about
    /// this stay. Returns whether the client had the cell.
    fn deactivate(&mut self, gone: CellDeactivate) -> bool {
        let Some(set) = &mut self.cells else {
            return false;
        };
        let is_gone = |record: &Record| {
            let epoch = record.stay.as_ref().map(|stay| stay.epoch);
            record.cell == gone.cell && epoch == gone.epoch
        };
        let Some(at) = set.records.iter().position(is_gone) else {
            return false;
        };
        set.records.remove(at);
        set.joints.forget(gone.cell);
        set.news += 1;
        set.changed = true;
        self.control_queue.retain(|message| {
            let of = match Message::decode(message) {
                Ok(Message::CellAction(asked)) => (asked.cell, asked.epoch),
                Ok(Message::CellLoaded(loaded)) => (loaded.cell, loaded.epoch),
                _ => return true,
            };
            (of.0, Some(of.1)) != (gone.cell, gone.epoch)
        });
        true
    }

    /// Takes a part of a large snapshot, if it is of a cell in the set.
    pub(super) fn take_cell_part(&mut self, part: &CellPart<'_>) -> bool {
        let Some(set) = self.cells.as_deref_mut().filter(|set| set.active) else {
            return false;
        };
        let believed = set.believes(part.tick);
        let Some(stay) = set.stay_mut(CellId(part.cell), part.epoch) else {
            return false;
        };
        if !believed || part.tick < stay.since {
            self.stats.malformed += 1;
        } else if let Some(whole) = stay.parts.take(part.tick, &part.part) {
            stay.take(part.tick, whole.into(), true, &mut self.stats);
            set.newest = set.newest.max(part.tick);
        }
        true
    }

    /// Takes a datagram with the changes of some cells.
    fn take_cells(&mut self, now: NetTime, payload: &[u8]) {
        let stats = &mut self.stats;
        let Some(set) = self.cells.as_deref_mut().filter(|set| set.active) else {
            stats.other_epoch += 1;
            return;
        };
        let cells = Cells::read(payload).ok();
        let Some(Cells { universe, pieces }) =
            cells.filter(|cells| set.believes(cells.universe.tick))
        else {
            stats.malformed += 1;
            return;
        };
        let tick = universe.tick;
        if set.sampled < Some(tick) && universe.since_us <= MOST_SINCE_US {
            set.sampled = Some(tick);
            self.clocks.sample(now, tick, universe.since_us);
            self.clocks.every = universe.every.max(1);
        }
        set.newest = set.newest.max(tick);
        set.changed = true;
        set.crossings.receive(&universe.crossings);
        for piece in &pieces {
            #[cfg(feature = "probes")]
            if set.lost == Some(piece.cell) {
                continue;
            }
            let Some(stay) = set.stay_mut(piece.cell, piece.epoch) else {
                stats.other_epoch += 1;
                continue;
            };
            if tick < stay.since {
                stats.stale += 1;
                continue;
            }
            match stay.join.take(tick, piece) {
                Ok(Some(whole)) => stay.take(tick, whole.into_owned().into(), false, stats),
                Ok(None) => {}
                Err(_) => stats.malformed += 1,
            }
        }
        if tick >= set.universe.tick {
            set.universe = universe;
        }
    }

    /// Keeps the snapshots that are rebuilt, and starts to rebuild others.
    fn rebuild_cells(&mut self, on: RebaseOn, mut audit: Option<&mut Vec<CellAudit>>) {
        let Some(set) = self.cells.as_deref_mut() else {
            return;
        };
        let (mut kept, mut past_classic) = (0, false);
        for record in &mut set.records {
            let Some(stay) = &mut record.stay else {
                continue;
            };
            while let Some((whole, made)) = stay.next(record.cell, on) {
                let Some(check) = stay.keep(&whole, made, &mut self.stats) else {
                    continue;
                };
                kept += 1;
                past_classic |= std::mem::take(&mut stay.adopting);
                if let Some(audit) = &mut audit {
                    audit.push(CellAudit {
                        cell: record.cell,
                        epoch: stay.epoch,
                        tick: whole.header.tick,
                        check,
                    });
                }
            }
        }
        set.news += kept;
        set.changed |= kept > 0;
        if past_classic {
            self.bases.ring.begin_epoch(self.epoch, None);
            self.bases.seat_commands.clear();
        }
    }

    /// Does what follows from new snapshots, levels and scenes.
    fn follow_cells(&mut self, now: NetTime, needs_scene: bool) {
        let drawn = self.drawn_tick(now);
        let seat = self.seat;
        let Some(set) = self.cells_mut() else {
            return;
        };
        if !std::mem::take(&mut set.changed) {
            return;
        }
        set.advance(drawn);
        let is_new = set.find_home(seat);
        let home = (set.home.as_ref()).map(|home| (home.cell, home.made.shown.clone()));
        let held = set
            .hold
            .take_if(|tick| (home.as_ref()).is_some_and(|(_, home)| home.tick == *tick));
        for loaded in set.loaded(needs_scene) {
            self.send(&Message::CellLoaded(loaded));
        }
        self.fresh |= is_new;
        let Some((cell, home)) = home else {
            return;
        };
        let spot = self.authority_spot();
        if let Some(tick) = held {
            self.look_from(spot);
            self.draw(time_us(self.rate, tick));
            if let Some(play) = &mut self.play {
                play.hold((*home).clone());
            }
        }
        // The cell that is shown can leave the set. The player then sees where
        // the host has the body, and prediction begins again from there.
        let is_here = |cell| self.cells().is_some_and(|set| set.stay(cell).is_some());
        if self.playing() && is_here(cell) && !self.view().cell.is_some_and(is_here) {
            self.look_from(spot);
            if let Some(play) = &mut self.play {
                play.show(home);
                play.world = None;
            }
            super::rebase_now(self, now);
        }
    }

    /// The host holds its world at `tick`. The players see that tick once it is
    /// here.
    pub(super) fn hold_cells(&mut self, tick: u64) -> bool {
        let Some(set) = self.cells_mut() else {
            return false;
        };
        set.hold = Some(tick);
        set.changed = true;
        true
    }

    /// The host goes on after `tick`.
    pub(super) fn resume_cells(&mut self, tick: u64) {
        if let Some(set) = self.cells_mut() {
            set.hold = None;
            set.newest = set.newest.max(tick);
        }
    }
}

impl Client {
    /// Hands over the level of a cell (`ClientEvent::NeedCell`), or why there
    /// is none. A cell that a character waits for, or stands in, ends the
    /// session without a level (`Refusal::Plan`). A cell that has its level, as
    /// the one of the classic form, keeps it.
    pub fn provide_cell(&mut self, now: NetTime, cell: CellId, level: Result<Level, String>) {
        self.change_record(now, cell, |record| {
            if !matches!(record.loaded, Some(Ok(_))) {
                record.loaded = Some(level);
            }
        });
    }

    /// The caller can draw `cell` (`ClientConfig::cell_scenes`).
    pub fn scene_ready(&mut self, now: NetTime, cell: CellId) {
        self.change_record(now, cell, |record| record.scene = true);
    }

    fn change_record(&mut self, now: NetTime, cell: CellId, change: impl FnOnce(&mut Record)) {
        let set = self
            .session_mut()
            .and_then(|session| session.cells.as_mut());
        if let Some(set) = set
            && let Some(record) = set.records.iter_mut().find(|record| record.cell == cell)
        {
            change(record);
            set.changed = true;
            self.work_cells(now);
        }
    }

    /// The cells of the player's set, and those that the client prepares.
    pub fn cells(&self) -> Vec<CellView> {
        let set = self.session().and_then(|session| session.cells.as_ref());
        set.map_or_else(Vec::new, |set| {
            set.records.iter().map(Record::view).collect()
        })
    }

    /// The cell with this player's body, in the cell form. While the client
    /// predicts, the body can be there earlier than on the host.
    pub fn home_cell(&self) -> Option<CellId> {
        self.session()?.view().cell
    }

    /// The snapshots of the cells that were rebuilt since the last call (with
    /// `ClientConfig::audit`).
    pub fn take_cell_audit(&mut self) -> Vec<CellAudit> {
        std::mem::take(&mut self.cell_audit)
    }

    /// The snapshot of `cell` at `tick`, while the client keeps it.
    #[cfg(feature = "probes")]
    pub fn cell_snapshot(&self, cell: CellId, tick: u64) -> Option<&CellRebuilt> {
        self.session()?.cells()?.stay(cell)?.ring.get(tick)
    }

    /// The level that the client plays `cell` with.
    #[cfg(feature = "probes")]
    pub fn cell_level(&self, cell: CellId) -> Option<&Level> {
        self.session()?.cells()?.record(cell)?.level()
    }

    /// From now on every piece of `cell` in a datagram gets lost, although the
    /// rest of the datagram arrives.
    #[cfg(feature = "probes")]
    pub fn lose_cell(&mut self, cell: Option<CellId>) {
        if let State::Connected(session) = &mut self.state
            && let Some(set) = &mut session.cells
        {
            set.lost = cell;
        }
    }

    /// Takes a message about the cells.
    pub(super) fn take_cell_message(&mut self, now: NetTime, message: Message<'_>) {
        let State::Connected(session) = &mut self.state else {
            return;
        };
        let believed = match message {
            Message::CellPrepare(told) => {
                let CellPrepare {
                    cell,
                    urgent,
                    place,
                } = told;
                let set = session.cells.get_or_insert_default();
                let record = set.record_or_new(cell);
                let is_some = record.is_some();
                if let Some(record) = record {
                    record.urgent = urgent;
                    let event = ClientEvent::NeedCell {
                        cell,
                        place,
                        urgent,
                    };
                    self.events.push_back(event);
                }
                is_some
            }
            Message::CellActivate(told) => session.activate(now, *told),
            Message::CellDeactivate(gone) => {
                if session.deactivate(gone) {
                    let cell = gone.cell;
                    self.events.push_back(ClientEvent::CellLeft { cell });
                }
                true
            }
            Message::CellNotice(notice) => {
                self.take_cell_notice(notice);
                true
            }
            _ => true,
        };
        if !believed {
            self.end(Refusal::Kicked("the host sent a malformed message".into()));
        }
    }

    /// Tells the caller what happened in a cell. A cell that is not the one
    /// with the player's body is named.
    fn take_cell_notice(&mut self, notice: CellNotice<'_>) {
        let State::Connected(session) = &mut self.state else {
            return;
        };
        let cell = notice.cell;
        let epoch = session.cells().and_then(|set| set.epoch(cell));
        let shown = session.view().cell;
        let event = match notice.admit(epoch) {
            Some(Message::Screen(screen)) => ClientEvent::Screen(screen),
            Some(Message::Sound(sound)) => ClientEvent::Sound(sound),
            Some(Message::Explosion(explosion)) => ClientEvent::Explosion(explosion),
            Some(Message::ModNotices {
                tick,
                epoch,
                notices,
            }) if epoch == session.epoch => ClientEvent::ModNotices {
                tick,
                epoch,
                notices,
            },
            Some(Message::ModNotices { notices, .. }) => {
                session.stats.other_epoch_notices += notices.len() as u64;
                return;
            }
            Some(Message::SeatPlace(place)) => ClientEvent::Place(place),
            Some(Message::SeatPorts(crafts)) => ClientEvent::Ports(crafts),
            Some(Message::SeatContacts(contacts)) if Some(contacts.epoch) == epoch => {
                ClientEvent::Contacts(contacts)
            }
            _ => return,
        };
        self.events.push_back(match shown == Some(cell) {
            true => event,
            false => ClientEvent::InCell {
                cell,
                event: Box::new(event),
            },
        });
    }

    /// Takes datagrams with changes of cells, which came in one packet.
    pub(super) fn take_cell_datagrams(&mut self, now: NetTime, payloads: &[&[u8]]) {
        if let State::Connected(session) = &mut self.state {
            for payload in payloads {
                session.take_cells(now, payload);
            }
        }
    }

    /// Goes on with the cells, without waiting for anything: it keeps the
    /// snapshots that are rebuilt, compares the levels that are loaded, and
    /// tells the host of the cells that are ready.
    pub(super) fn work_cells(&mut self, now: NetTime) {
        let State::Connected(session) = &mut self.state else {
            return;
        };
        if session.cells.is_none() {
            return;
        }
        let audit = self.config.audit.then_some(&mut self.cell_audit);
        session.rebuild_cells(self.config.rebase_on, audit);
        if !self.compare_levels(now) {
            return;
        }
        let State::Connected(session) = &mut self.state else {
            return;
        };
        session.follow_cells(now, self.config.cell_scenes);
        if session.cells().is_some() {
            self.try_start(now);
        }
    }

    /// Compares the levels that the caller loaded with the host's. The session
    /// ends when one differs, and when one is missing that a character needs.
    fn compare_levels(&mut self, now: NetTime) -> bool {
        let State::Connected(session) = &mut self.state else {
            return false;
        };
        let (host_target, set) = (session.host_target, &mut session.cells);
        let Some(set) = set.as_deref_mut().filter(|set| set.changed) else {
            return true;
        };
        let home = set.home();
        for record in &mut set.records {
            let level = match &record.loaded {
                Some(Ok(level)) => level,
                Some(Err(why)) if record.urgent || home == Some(record.cell) => {
                    let why = why.clone();
                    self.leave(now, Refusal::Plan(why));
                    return false;
                }
                _ => continue,
            };
            let announced = record.stay.as_mut().and_then(|stay| stay.announced.take());
            let Some(announced) = announced else {
                continue;
            };
            match super::same_level(&announced, level.clone(), host_target) {
                Ok(level) => record.loaded = Some(Ok(level)),
                Err(differs) => {
                    self.leave_differing(now, *differs);
                    return false;
                }
            }
        }
        true
    }
}

#[cfg(feature = "probes")]
pub mod probes {
    use sim::contacts::ContactLevel;
    use sim::{CellFrame, SimId};

    use super::*;
    use crate::Peer;
    use crate::handshake::Credentials;
    use crate::session::client::ClientConfig;
    use crate::session::contacts::SeatContacts;
    use crate::wire::{ClientModsSummary, PeerTarget};

    fn test_client() -> Client {
        let credentials = Credentials {
            build: "test".to_string(),
            rules_edition: 0,
            combat_modes: Vec::new(),
            sync_capable: false,
            games: Vec::new(),
            name: "pilot".to_string(),
            reconnect: None,
            client_mods: ClientModsSummary::default(),
            target: PeerTarget::default(),
        };
        let mut client = Client::connect(
            credentials,
            Peer::Local(0),
            1,
            NetTime(0),
            ClientConfig::default(),
        )
        .expect("connect");
        client.accepted(NetTime(0), 1, Some(10_000));
        assert!(matches!(
            client.poll_event(),
            Some(ClientEvent::Accepted { .. })
        ));
        client
    }

    fn activate(client: &mut Client, cell: CellId, epoch: u16, adopt: bool) {
        client.take_cell_message(
            NetTime(0),
            Message::CellActivate(Box::new(CellActivate {
                cell,
                epoch,
                adopt,
                tick: 1,
                frame: CellFrame::root(cell),
                portals: Vec::new(),
                level: None,
            })),
        );
    }

    pub fn cell_notice_delivers_seat_contacts_for_shown_and_other_cells() {
        let mut client = test_client();
        let home = CellId(0);
        let other = CellId(1);
        activate(&mut client, home, 2, true);
        activate(&mut client, other, 3, false);

        // Contacts for the shown home cell arrive as `ClientEvent::Contacts`.
        let home_contacts = SeatContacts {
            epoch: 2,
            craft: Some(SimId(10)),
            found: vec![(SimId(20), ContactLevel::Identified)],
        };
        client.take_cell_message(
            NetTime(1),
            Message::CellNotice(CellNotice {
                cell: home,
                epoch: 2,
                message: Box::new(Message::SeatContacts(home_contacts.clone())),
            }),
        );
        assert_eq!(
            client.poll_event(),
            Some(ClientEvent::Contacts(home_contacts))
        );

        // Contacts for another active cell are wrapped in `ClientEvent::InCell`.
        let other_contacts = SeatContacts {
            epoch: 3,
            craft: Some(SimId(30)),
            found: vec![(SimId(40), ContactLevel::Scanned)],
        };
        client.take_cell_message(
            NetTime(2),
            Message::CellNotice(CellNotice {
                cell: other,
                epoch: 3,
                message: Box::new(Message::SeatContacts(other_contacts.clone())),
            }),
        );
        assert_eq!(
            client.poll_event(),
            Some(ClientEvent::InCell {
                cell: other,
                event: Box::new(ClientEvent::Contacts(other_contacts)),
            })
        );

        // Mismatched notice epoch or inner SeatContacts epoch is dropped.
        let wrong_inner = SeatContacts {
            epoch: 99,
            craft: Some(SimId(10)),
            found: Vec::new(),
        };
        client.take_cell_message(
            NetTime(3),
            Message::CellNotice(CellNotice {
                cell: home,
                epoch: 2,
                message: Box::new(Message::SeatContacts(wrong_inner)),
            }),
        );
        client.take_cell_message(
            NetTime(4),
            Message::CellNotice(CellNotice {
                cell: home,
                epoch: 99,
                message: Box::new(Message::SeatContacts(SeatContacts {
                    epoch: 99,
                    craft: Some(SimId(10)),
                    found: Vec::new(),
                })),
            }),
        );
        assert_eq!(client.poll_event(), None);
    }
}
