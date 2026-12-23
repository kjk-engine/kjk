//! The encoding of one send in a session with several active cells.
//!
//! One job makes the send of every player whose character is in the same cell
//! and to whom something is due. These players have mostly the same cells and
//! often the same snapshots of them. The work that they have in common is done
//! once:
//!
//! - The state of a cell at a tick is made and hashed once for all jobs
//!   (`CellNow`).
//! - Players with the same snapshot who are sent the same rows get the same
//!   bytes (`Encodings`).
//! - Every other change of a row is encoded once for the job (`RowCache`).
//!
//! The job runs without the lock of the server. It takes shared copies of
//! everything that it reads.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, OnceLock};

use sim::{
    CellFrame, CellId, FramePos, Kind as EntityKind, Redacted, Seat, SimId, Snapshot, TickInput,
};

use super::super::cells_msg::{CellChange, UniversePart, datagrams};
use super::super::cells_rows::{
    CellRows, ChooseScratch, DeltaCache, Skips, Wish, choose_rows_into,
};
use super::super::msg::put_cell_seats;
use super::super::parts::{Kind, MAX_PARTS, PART};
use super::IDLE_TICKS;
use crate::codec::{CellState, Check, MAX_DELTA, Pick, RowCache, RowScratch, Sent, encode_state};

/// What a player was sent of a cell at one tick.
#[derive(Debug, Clone)]
pub(super) struct SentView {
    pub state: CellState,
    /// The commands of the seats that went with it.
    pub commands: Arc<TickInput>,
    /// It has everything that the player may know of. No row waits, and no new
    /// row was left out.
    pub is_all: bool,
}

impl SentView {
    /// What a player was sent in the classic form. That form does not say
    /// whether a row waits, so nobody knows whether it is all.
    pub fn adopted(state: CellState, commands: Arc<TickInput>) -> SentView {
        SentView {
            state,
            commands,
            is_all: false,
        }
    }
}

impl Sent for SentView {
    fn tick(&self) -> u64 {
        self.state.tick
    }

    fn was_read(&self) -> bool {
        true
    }
}

/// A cell as the host stepped it last. A copy shares everything.
#[derive(Debug, Clone)]
pub(super) struct CellNow {
    pub cell: CellId,
    pub frame: CellFrame,
    /// The frame's bytes (`sim::cell_frame_bytes`).
    pub frame_bytes: Arc<[u8]>,
    pub snapshot: Arc<Snapshot>,
    /// The state of an earlier tick, which shares with this one what did not
    /// change.
    before: Option<Made>,
    made: Arc<OnceLock<Made>>,
}

#[derive(Debug, Clone)]
struct Made {
    state: CellState,
    /// Nothing in the cell has changed since this tick.
    quiet_since: u64,
}

impl CellNow {
    /// The cell after a step. `before` is what this returned for an earlier
    /// tick of the same cell.
    pub fn new(snapshot: Arc<Snapshot>, frame: CellFrame, before: Option<CellNow>) -> CellNow {
        let same_frame = before.as_ref().filter(|before| before.frame == frame);
        let frame_bytes = same_frame.map_or_else(
            || sim::cell_frame_bytes(&frame).into(),
            |before| before.frame_bytes.clone(),
        );
        CellNow {
            cell: frame.id,
            frame,
            frame_bytes,
            snapshot,
            before: before.and_then(|before| before.made.get().cloned().or(before.before)),
            made: Arc::default(),
        }
    }

    /// The state for the network. The first job that asks makes it.
    fn made(&self) -> &Made {
        self.made.get_or_init(|| {
            let before = self.before.as_ref();
            let base = before.map(|before| &before.state);
            let state = CellState::stepped(&self.snapshot, self.frame_bytes.clone(), base);
            let quiet = before.filter(|before| state.shows_what(&before.state));
            Made {
                quiet_since: quiet.map_or(state.tick, |before| before.quiet_since),
                state,
            }
        })
    }

    /// Whether nothing in the cell has changed for `IDLE_TICKS`, and the player
    /// who has `base` has it all.
    fn idle_for(&self, base: &SentView) -> bool {
        let made = self.made();
        let quiet = made.state.tick.saturating_sub(made.quiet_since);
        quiet >= u64::from(IDLE_TICKS) && base.is_all && base.state.tick >= made.quiet_since
    }
}

/// How a cell goes to a player.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Goal {
    /// What changed since the player's base, as there is room. Without a base
    /// it is the cell's keyframe.
    Send,
    /// Everything that the player may know of, in message 29, because the world
    /// stops after this tick.
    Hold,
}

/// One cell for one player.
#[derive(Debug)]
pub(super) struct TargetCell {
    /// Its place in `CellsJob::cells`.
    pub now: usize,
    pub epoch: u16,
    pub goal: Goal,
    pub base: Option<SentView>,
    /// The check of the state that the player was sent of this tick before. A
    /// client does not take a difference to a tick that it has. If the last
    /// state before a hold is another one, it goes as a keyframe.
    pub had: Option<Check>,
    /// The character is in the cell.
    pub own: bool,
    pub eye: FramePos,
    pub always: Vec<SimId>,
    pub skips: Skips,
}

/// One player to whom something is due.
#[derive(Debug)]
pub(super) struct Target {
    pub seat: Seat,
    pub conn_id: u64,
    pub body: Option<SimId>,
    pub hidden: Arc<BTreeSet<SimId>>,
    /// The entities whose crossings the player has not confirmed.
    pub crossed: BTreeSet<SimId>,
    pub universe: UniversePart,
    /// Cells in which nothing changes are in this send too.
    pub with_idle: bool,
    pub cells: Vec<TargetCell>,
}

/// An encoding job (see the module docs).
#[derive(Debug)]
pub(super) struct CellsJob {
    pub(super) id: u64,
    pub(super) encode_gen: u64,
    /// Each player gets only its own commands back, because there are many
    /// seats.
    pub(super) own_commands: bool,
    pub(super) input: Arc<TickInput>,
    pub(super) cells: Vec<CellNow>,
    pub(super) targets: Vec<Target>,
}

/// A finished job, for `Server::finish_encode`.
#[derive(Debug)]
pub(super) struct CellsDone {
    pub(super) id: u64,
    pub(super) encode_gen: u64,
    pub(super) targets: Vec<TargetDone>,
}

#[derive(Debug)]
pub(super) struct TargetDone {
    pub seat: Seat,
    pub conn_id: u64,
    pub payloads: Vec<Vec<u8>>,
    pub cells: Vec<CellDone>,
}

#[derive(Debug)]
pub(super) struct CellDone {
    pub cell: CellId,
    pub epoch: u16,
    pub view: SentView,
    pub skips: Skips,
    /// What goes in message 29 instead of a datagram.
    pub reliable: Option<(Kind, Vec<u8>)>,
    /// The snapshot has so many bytes, which is more than a client takes.
    pub too_large: Option<usize>,
}

/// Key identifying an encoded cell view shared across receivers of one job.
type EncodeKey = (usize, Option<(u64, Check)>, Check);

/// The finished bytes of a cell, by the place of the cell in the job, the base
/// and the view. Two views with the same check have the same content.
type Encodings = HashMap<EncodeKey, (Vec<u8>, usize)>;

/// What is known of a target after its rows were chosen: for each cell in the
/// send its place in `Target::cells`, and the view.
type Chosen = Vec<(usize, SentView)>;

struct JobScratch {
    deltas: DeltaCache,
    choose: ChooseScratch,
    rows: Option<RowScratch>,
    encodings: Encodings,
    key_counts: HashMap<EncodeKey, u32>,
    wish_pool: Vec<Vec<Wish>>,
}

impl Default for JobScratch {
    fn default() -> Self {
        Self {
            deltas: DeltaCache::with_capacity(512),
            choose: ChooseScratch::default(),
            rows: Some(RowScratch::default()),
            encodings: Encodings::with_capacity(16),
            key_counts: HashMap::with_capacity(16),
            wish_pool: Vec::new(),
        }
    }
}

thread_local! {
    static JOB_SCRATCH: RefCell<JobScratch> = RefCell::new(JobScratch::default());
}

impl CellsJob {
    /// Whether a cell goes to a player without a base.
    pub(super) fn is_keyframe(&self) -> bool {
        let mut cells = self.targets.iter().flat_map(|target| &target.cells);
        cells.any(|cell| cell.base.is_none())
    }

    /// Makes the sends.
    pub(super) fn run(mut self) -> CellsDone {
        JOB_SCRATCH.with(|cell| {
            let mut scratch = cell.borrow_mut();
            scratch.deltas.clear();
            let mut told = Told::default();
            let chosen: Vec<Chosen> = {
                let JobScratch {
                    deltas,
                    choose,
                    wish_pool,
                    ..
                } = &mut *scratch;
                (self.targets.iter_mut())
                    .map(|target| {
                        let send = Choice {
                            cells: &self.cells,
                            input: &self.input,
                            own_commands: self.own_commands,
                        };
                        let chosen = send.views(target, &mut told, deltas, choose, wish_pool);
                        for (at, view) in &chosen {
                            let cell = &mut target.cells[*at];
                            let other = cell.had.is_some_and(|had| had != view.state.check);
                            cell.base.take_if(|_| cell.goal == Goal::Hold && other);
                        }
                        chosen
                    })
                    .collect()
            };
            let mut cache = RowCache::from_scratch(scratch.rows.take().unwrap_or_default());
            scratch.encodings.clear();
            scratch.key_counts.clear();
            if self.targets.len() > 1 {
                for (target, chosen) in self.targets.iter().zip(&chosen) {
                    for (at, view) in chosen {
                        let cell = &target.cells[*at];
                        let from = cell
                            .base
                            .as_ref()
                            .map(|base| (base.state.tick, base.state.check));
                        let key = (cell.now, from, view.state.check);
                        *scratch.key_counts.entry(key).or_insert(0) += 1;
                    }
                }
            }
            let JobScratch {
                encodings,
                key_counts,
                ..
            } = &mut *scratch;
            let bytes: Vec<Vec<(Vec<u8>, usize)>> = (self.targets.iter().zip(&chosen))
                .map(|(target, chosen)| {
                    (chosen.iter())
                        .map(|(at, view)| {
                            encode(&target.cells[*at], view, &mut cache, encodings, key_counts)
                        })
                        .collect()
                })
                .collect();
            scratch.rows = Some(cache.into_scratch());
            scratch.encodings.clear();
            scratch.key_counts.clear();
            scratch.deltas.clear();
            let targets = (self.targets.into_iter().zip(chosen).zip(bytes))
                .map(|((target, chosen), bytes)| finish(&self.cells, target, chosen, bytes))
                .collect();
            CellsDone {
                id: self.id,
                encode_gen: self.encode_gen,
                targets,
            }
        })
    }
}

/// The bytes of `view` for the player of `cell`, and their length before they
/// were packed.
fn encode<'a>(
    cell: &'a TargetCell,
    view: &'a SentView,
    cache: &mut RowCache<'a>,
    encodings: &mut Encodings,
    key_counts: &HashMap<EncodeKey, u32>,
) -> (Vec<u8>, usize) {
    let base = cell.base.as_ref();
    let from = base.map(|base| (base.state.tick, base.state.check));
    let key = (cell.now, from, view.state.check);
    let shared = key_counts.get(&key).copied().unwrap_or(0) > 1;
    let (mut out, unpacked) = if shared {
        let (bytes, unpacked) = (encodings.entry(key)).or_insert_with(|| {
            let mut bytes = Vec::with_capacity(1400);
            let base = base.map(|base| &base.state);
            let unpacked = encode_state(&view.state, base, cache, &mut bytes);
            (bytes, unpacked)
        });
        let mut out = Vec::with_capacity(bytes.len() + 64);
        out.extend_from_slice(bytes);
        (out, *unpacked)
    } else {
        let mut out = Vec::with_capacity(1400);
        let base = base.map(|base| &base.state);
        let unpacked = encode_state(&view.state, base, cache, &mut out);
        (out, unpacked)
    };
    let none = TickInput::default();
    let before = base.map_or(&none, |base| &base.commands);
    let waiting = view.state.waiting();
    put_cell_seats(&mut out, &view.commands, before, None, waiting);
    (out, unpacked)
}

/// Puts the finished bytes of a target in datagrams, or in message 29.
fn finish(
    cells: &[CellNow],
    target: Target,
    chosen: Chosen,
    bytes: Vec<(Vec<u8>, usize)>,
) -> TargetDone {
    let whole = |cell: &TargetCell| cell.goal == Goal::Hold || cell.base.is_none();
    let changes: Vec<CellChange> = (chosen.iter().zip(&bytes))
        .map(|((at, _), (bytes, _))| (&target.cells[*at], bytes))
        .filter(|(cell, _)| !whole(cell))
        .map(|(cell, bytes)| CellChange {
            cell: cells[cell.now].cell,
            epoch: cell.epoch,
            bytes,
        })
        .collect();
    let holds = (target.cells.iter()).any(|cell| cell.goal == Goal::Hold);
    let left_out = chosen.len() < target.cells.len();
    let nothing_new =
        left_out && changes.is_empty() && target.universe.crossings.entries.is_empty();
    let own = (target.cells.iter().find(|cell| cell.own)).map(|cell| cells[cell.now].cell);
    let made = match holds || nothing_new {
        true => Default::default(),
        false => datagrams(&target.universe, own.unwrap_or(CellId(0)), &changes),
    };
    let mut kept: Vec<Option<TargetCell>> = target.cells.into_iter().map(Some).collect();
    let cells = (chosen.into_iter().zip(bytes))
        .filter_map(|((at, view), (bytes, unpacked))| {
            let from = kept[at].take()?;
            let cell = cells[from.now].cell;
            let reliable = whole(&from) || made.large.contains(&cell);
            let kind = match from.base {
                Some(_) => Kind::Difference,
                None => Kind::Keyframe,
            };
            let most = bytes.len() > MAX_PARTS * PART || unpacked > MAX_DELTA;
            Some(CellDone {
                cell,
                epoch: from.epoch,
                view,
                skips: from.skips,
                too_large: most.then(|| bytes.len().max(unpacked)),
                reliable: reliable.then_some((kind, bytes)),
            })
        })
        .collect();
    TargetDone {
        seat: target.seat,
        conn_id: target.conn_id,
        payloads: made.payloads,
        cells,
    }
}

/// The tails for players who may not know of some entities, by the place of the
/// cell and the set of entities. Players often have the same set.
#[derive(Default)]
struct Told(HashMap<(usize, *const BTreeSet<SimId>), Option<Redacted>>);

impl Told {
    /// The tail of the cell at `at` without `hidden`. None when nothing is
    /// hidden.
    fn of(
        &mut self,
        cells: &[CellNow],
        at: usize,
        hidden: &Arc<BTreeSet<SimId>>,
    ) -> Option<&Redacted> {
        if hidden.is_empty() {
            return None;
        }
        let redacted = || cells[at].snapshot.redacted(hidden);
        (self.0.entry((at, Arc::as_ptr(hidden))))
            .or_insert_with(redacted)
            .as_ref()
    }
}

/// The choice of the rows of one send.
struct Choice<'a> {
    cells: &'a [CellNow],
    input: &'a TickInput,
    own_commands: bool,
}

impl Choice<'_> {
    /// What `target` is sent of each of its cells.
    fn views(
        &self,
        target: &mut Target,
        told: &mut Told,
        deltas: &mut DeltaCache,
        choose: &mut ChooseScratch,
        wish_pool: &mut Vec<Vec<Wish>>,
    ) -> Chosen {
        let mut sent = Vec::with_capacity(target.cells.len());
        let mut wishes = Vec::with_capacity(target.cells.len());
        for (at, cell) in target.cells.iter().enumerate() {
            let waits = cell.goal == Goal::Send && !target.with_idle;
            let idle = |base| self.cells[cell.now].idle_for(base);
            if !(waits && cell.base.as_ref().is_some_and(idle)) {
                sent.push(at);
                let mut buf = wish_pool.pop().unwrap_or_default();
                self.fill_wishes(target, cell, &mut buf);
                wishes.push(buf);
            }
        }
        let mut skips: Vec<Skips> = (sent.iter())
            .map(|at| std::mem::take(&mut target.cells[*at].skips))
            .collect();
        let mut rows: Vec<CellRows> = (sent.iter().zip(wishes).zip(&mut skips))
            .map(|((at, wishes), skips)| {
                let cell = &target.cells[*at];
                CellRows {
                    now: &self.cells[cell.now].made().state,
                    own: cell.own,
                    base: cell.base.as_ref().map(|base| &base.state),
                    wishes,
                    skips,
                }
            })
            .collect();
        let picks = choose_rows_into(&mut rows, deltas, choose);
        let views: Vec<SentView> = (rows.iter().zip(&sent).zip(picks))
            .map(|((row, at), picks)| {
                let cell = &target.cells[*at];
                let redacted = told.of(self.cells, cell.now, &target.hidden);
                let known = |wish: &&Wish| **wish != Wish::Hidden;
                let new = |pick: &Pick| matches!(pick, Pick::Now(_));
                SentView {
                    state: row.now.view(row.base, picks, redacted),
                    commands: Arc::new(self.commands(target, cell)),
                    is_all: picks.iter().all(new)
                        && picks.len() == row.wishes.iter().filter(known).count(),
                }
            })
            .collect();
        for row in rows {
            wish_pool.push(row.wishes);
        }
        for (at, skips) in sent.iter().zip(skips) {
            target.cells[*at].skips = skips;
        }
        sent.into_iter().zip(views).collect()
    }

    /// What the player is sent of each entity of a cell.
    fn fill_wishes(&self, target: &Target, cell: &TargetCell, out: &mut Vec<Wish>) {
        out.clear();
        let now = &self.cells[cell.now];
        let entities = &now.snapshot.entities;
        out.reserve(entities.len());
        if target.hidden.is_empty() && cell.goal == Goal::Hold {
            out.resize(entities.len(), Wish::Always);
            return;
        }
        let eye = (now.frame.since(cell.eye.moved_steps)).apply_metres(cell.eye.at);
        if target.hidden.is_empty() && cell.always.is_empty() && target.crossed.is_empty() {
            for entity in entities {
                let wish = if Some(entity.id) == target.body {
                    Wish::Always
                } else {
                    let dx = entity.position[0] - eye[0];
                    let dy = entity.position[1] - eye[1];
                    let dz = entity.position[2] - eye[2];
                    Wish::Near(dx * dx + dy * dy + dz * dz)
                };
                out.push(wish);
            }
            return;
        }
        for entity in entities {
            let id = entity.id;
            let wish = if Some(id) == target.body {
                Wish::Always
            } else if target.hidden.contains(&id) {
                Wish::Hidden
            } else if cell.goal == Goal::Hold
                || cell.always.contains(&id)
                || target.crossed.contains(&id)
            {
                Wish::Always
            } else {
                let dx = entity.position[0] - eye[0];
                let dy = entity.position[1] - eye[1];
                let dz = entity.position[2] - eye[2];
                Wish::Near(dx * dx + dy * dy + dz * dz)
            };
            out.push(wish);
        }
    }

    /// The commands that go with a cell: those of the characters there that the
    /// player may know of. With many seats it is only the player's own one.
    fn commands(&self, target: &Target, cell: &TargetCell) -> TickInput {
        let mut commands = TickInput::default();
        if self.own_commands {
            if let Some(command) = self.input.get(target.seat).filter(|_| cell.own) {
                commands.insert(target.seat, *command);
            }
            return commands;
        }
        let there = &self.cells[cell.now].snapshot;
        for (seat, command) in self.input.iter() {
            let known = |id| Some(id) == target.body || !target.hidden.contains(&id);
            if there.body(seat).is_some_and(|body| known(body.id))
                && !hides_player(there, seat, &target.hidden)
            {
                commands.insert(seat, *command);
            }
        }
        commands
    }
}

/// Whether the character of `seat` itself is hidden, while its player moves
/// another body.
fn hides_player(there: &Snapshot, seat: Seat, hidden: &BTreeSet<SimId>) -> bool {
    !hidden.is_empty()
        && (there.entities.iter())
            .any(|entity| entity.kind == EntityKind::Avatar(seat) && hidden.contains(&entity.id))
}
