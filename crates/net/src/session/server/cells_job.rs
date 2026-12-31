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
//! - Every other change of a row is encoded once for the job (`RowCache`), and
//!   how long it is was estimated once (`Estimates`).
//!
//! The job runs without the lock of the server. It takes shared copies of
//! everything that it reads.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, OnceLock};

use sim::interest::Drawn;
use sim::{
    CellFrame, CellId, EntityPart, FramePos, Kind as EntityKind, Redacted, Seat, SimId, Snapshot,
    TickInput, Unknown,
};

use super::super::cells_msg::{CellChange, UniversePart, datagrams};
use super::super::cells_rows::{CellRows, Estimates, Skips, Wish, choose_rows};
use super::super::drawn::{self, Crafts, Turns};
use super::super::msg::put_cell_seats;
use super::super::parts::Kind;
use super::IDLE_TICKS;
use crate::codec::{
    CellState, Check, CraftPick, MAX_DELTA, MAX_SENT_VISITOR_BYTES, Pick, RowCache, Sent,
    encode_state,
};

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
    /// The cell is in this send also when nothing changes in it.
    pub with_idle: bool,
    /// The crafts that the player only sees.
    pub drawn: Vec<Drawn>,
    /// The player is sent only what the sensors know (`sim::Unknown::by_sensors`).
    pub by_sensors: bool,
    pub skips: Skips,
    pub turns: Turns,
}

/// One player to whom something is due.
#[derive(Debug)]
pub(super) struct Target {
    pub seat: Seat,
    pub conn_id: u64,
    pub body: Option<SimId>,
    pub hidden: Arc<BTreeSet<SimId>>,
    /// The crafts of whose goods the player may not know.
    pub sealed: Arc<BTreeSet<SimId>>,
    /// The entities whose crossings the player has not confirmed.
    pub crossed: BTreeSet<SimId>,
    pub universe: UniversePart,
    /// Cells in which nothing changes are in this send too.
    pub with_idle: bool,
    /// The most bytes of changed rows for the cell of the body.
    pub own_bytes: usize,
    /// The most bytes for the crafts of all cells that the player only sees.
    pub drawn_bytes: usize,
    pub cells: Vec<TargetCell>,
}

/// An encoding job (see the module docs).
#[derive(Debug)]
pub(super) struct CellsJob {
    pub(super) id: u64,
    pub(super) encode_gen: u64,
    /// The session has more than 4 seats. Each player then gets only its own
    /// commands back.
    pub(super) many_seats: bool,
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
    /// How many of the bytes for crafts that the player only sees were used.
    pub drawn_bytes: usize,
}

#[derive(Debug)]
pub(super) struct CellDone {
    pub cell: CellId,
    pub epoch: u16,
    pub view: SentView,
    pub skips: Skips,
    pub turns: Turns,
    /// What goes in message 29 instead of a datagram.
    pub reliable: Option<(Kind, Vec<u8>)>,
    /// Why a client does not take the snapshot, if it is too large.
    pub too_large: Option<String>,
}

/// The finished bytes of a cell, by the place of the cell in the job, the base
/// and the view. Two views with the same check have the same content.
type Encodings = HashMap<(usize, Option<(u64, Check)>, Check), (Vec<u8>, usize)>;

/// What is known of a target after its rows were chosen: for each cell in the
/// send its place in `Target::cells`, the view, and the places of the crafts that
/// the player only sees (`drawn::Chosen`).
type Chosen = Vec<(usize, SentView, Vec<u8>)>;

/// How often the rows of a cell waited for a player.
type Waited = (Skips, Turns);

impl CellsJob {
    /// Whether a cell goes to a player without a base.
    pub(super) fn is_keyframe(&self) -> bool {
        let mut cells = self.targets.iter().flat_map(|target| &target.cells);
        cells.any(|cell| cell.base.is_none())
    }

    /// Makes the sends.
    pub(super) fn run(mut self) -> CellsDone {
        let mut waited: Vec<Vec<Waited>> = (self.targets.iter_mut())
            .map(|target| {
                let cells = target.cells.iter_mut();
                cells
                    .map(|cell| {
                        let skips = std::mem::take(&mut cell.skips);
                        (skips, std::mem::take(&mut cell.turns))
                    })
                    .collect()
            })
            .collect();
        let mut chosen: Vec<Chosen> = {
            let mut told = Told::default();
            let mut estimates = Estimates::default();
            let send = Choice {
                cells: &self.cells,
                input: &self.input,
                many_seats: self.many_seats,
            };
            (self.targets.iter().zip(&mut waited))
                .map(|(target, waited)| send.views(target, waited, &mut told, &mut estimates))
                .collect()
        };
        for ((target, chosen), waited) in self.targets.iter_mut().zip(&mut chosen).zip(waited) {
            for (cell, waited) in target.cells.iter_mut().zip(waited) {
                (cell.skips, cell.turns) = waited;
            }
            for (at, view, _) in chosen {
                let cell = &mut target.cells[*at];
                let other = cell.had.is_some_and(|had| had != view.state.check);
                cell.base.take_if(|_| cell.goal == Goal::Hold && other);
            }
        }
        let mut cache = RowCache::default();
        let mut encodings = Encodings::default();
        let bytes: Vec<Vec<(Vec<u8>, usize)>> = (self.targets.iter().zip(&chosen))
            .map(|(target, chosen)| {
                (chosen.iter())
                    .map(|(at, view, places)| {
                        let cell = &target.cells[*at];
                        encode(cell, view, places, &mut cache, &mut encodings)
                    })
                    .collect()
            })
            .collect();
        drop(cache);
        let targets = (self.targets.into_iter().zip(chosen).zip(bytes))
            .map(|((target, chosen), bytes)| finish(&self.cells, target, chosen, bytes))
            .collect();
        CellsDone {
            id: self.id,
            encode_gen: self.encode_gen,
            targets,
        }
    }
}

/// The bytes of `view` for the player of `cell`, and their length before they
/// were packed.
fn encode<'a>(
    cell: &'a TargetCell,
    view: &'a SentView,
    places: &[u8],
    cache: &mut RowCache<'a>,
    encodings: &mut Encodings,
) -> (Vec<u8>, usize) {
    let base = cell.base.as_ref();
    let from = base.map(|base| (base.state.tick, base.state.check));
    let (bytes, unpacked) =
        (encodings.entry((cell.now, from, view.state.check))).or_insert_with(|| {
            let mut bytes = Vec::new();
            let base = base.map(|base| &base.state);
            let unpacked = encode_state(&view.state, base, cache, &mut bytes);
            (bytes, unpacked)
        });
    let mut bytes = bytes.clone();
    let none = TickInput::default();
    let before = base.map_or(&none, |base| &base.commands);
    let waiting = view.state.waiting();
    put_cell_seats(&mut bytes, &view.commands, before, None, waiting, places);
    (bytes, *unpacked)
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
        .map(|((at, ..), (bytes, _))| (&target.cells[*at], bytes))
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
    let drawn_bytes = chosen.iter().map(|(.., places)| places.len()).sum();
    let cells = (chosen.into_iter().zip(bytes))
        .filter_map(|((at, view, _), (bytes, unpacked))| {
            let from = kept[at].take()?;
            let cell = cells[from.now].cell;
            let reliable = whole(&from) || made.large.contains(&cell);
            let kind = match from.base {
                Some(_) => Kind::Difference,
                None => Kind::Keyframe,
            };
            let sizes = [
                ("the snapshot", bytes.len().max(unpacked), MAX_DELTA),
                (
                    "what is known of the visitors",
                    view.state.visitor_bytes(),
                    MAX_SENT_VISITOR_BYTES,
                ),
            ];
            let too_large = sizes.iter().find(|(_, size, most)| size > most);
            let told = |(what, size, most): &(&str, usize, usize)| {
                format!(
                    "{what} of cell {} takes {size} bytes, more than {most}",
                    cell.0
                )
            };
            Some(CellDone {
                cell,
                epoch: from.epoch,
                view,
                skips: from.skips,
                turns: from.turns,
                too_large: too_large.map(told),
                reliable: reliable.then_some((kind, bytes)),
            })
        })
        .collect();
    TargetDone {
        seat: target.seat,
        conn_id: target.conn_id,
        payloads: made.payloads,
        cells,
        drawn_bytes,
    }
}

/// The tails for players who may not know of some entities. Players often have
/// the same sets of entities.
#[derive(Default)]
struct Told(HashMap<ToldTo, Option<Redacted>>);

/// The place of a cell, the two sets of entities, and whether the player is sent
/// only what the sensors know.
type ToldTo = (usize, [*const BTreeSet<SimId>; 2], bool);

impl Told {
    /// The tail of `cell` without what `target` may not know of. None when nothing is
    /// hidden.
    fn of(&mut self, cells: &[CellNow], cell: &TargetCell, target: &Target) -> Option<&Redacted> {
        let unknown = Unknown {
            hidden: &target.hidden,
            sealed: &target.sealed,
            by_sensors: cell.by_sensors,
        };
        if unknown.is_nothing() {
            return None;
        }
        let now = &cells[cell.now];
        let redacted = || (now.snapshot).without(unknown, Some(&now.made().state.parts));
        let sets = [&target.hidden, &target.sealed].map(Arc::as_ptr);
        (self.0.entry((cell.now, sets, cell.by_sensors)))
            .or_insert_with(redacted)
            .as_ref()
    }
}

/// The choice of the rows of one send.
struct Choice<'a> {
    cells: &'a [CellNow],
    input: &'a TickInput,
    many_seats: bool,
}

impl<'a> Choice<'a> {
    /// What `target` is sent of each of its cells. `waited` has one entry for
    /// each of them.
    fn views(
        &self,
        target: &'a Target,
        waited: &'a mut [Waited],
        told: &mut Told,
        estimates: &mut Estimates<'a>,
    ) -> Chosen {
        let mut room = target.drawn_bytes;
        let (sent, mut rows): (Vec<_>, Vec<CellRows>) = (target.cells.iter().zip(waited))
            .enumerate()
            .filter(|(_, (cell, _))| {
                let waits = cell.goal == Goal::Send && !target.with_idle && !cell.with_idle;
                let idle = |base| self.cells[cell.now].idle_for(base);
                !(waits && cell.base.as_ref().is_some_and(idle))
            })
            .map(|(at, (cell, (skips, turns)))| {
                let now = &self.cells[cell.now].made().state;
                let base = cell.base.as_ref().map(|base| &base.state);
                let redacted = told.of(self.cells, cell, target);
                let shown = redacted.map_or(&now.parts.crafts, |told| &told.crafts);
                // The kept bodies are places in the frame of the base.
                let same_frame = base.is_some_and(|base| {
                    base.frame == now.frame
                        || sim::read_cell_frame(&base.frame).is_ok_and(|frame| {
                            frame.moved_steps == self.cells[cell.now].frame.moved_steps
                        })
                });
                let crafts = Crafts {
                    now: shown,
                    base: base.filter(|_| same_frame && cell.goal == Goal::Send),
                    drawn: &cell.drawn,
                    shots: redacted
                        .map_or(&self.cells[cell.now].snapshot.shots, |told| &told.flying),
                    time_ms: self.cells[cell.now].snapshot.time_ms,
                    turns,
                };
                let crafts = drawn::choose(crafts, &mut room);
                let rows = CellRows {
                    now,
                    own: cell.own,
                    base,
                    wishes: self.wishes(target, cell, &only_drawn(shown, &crafts.picks)),
                    skips,
                };
                ((at, crafts), rows)
            })
            .unzip();
        let picks = choose_rows(&mut rows, target.own_bytes, estimates);
        let views = (rows.iter().zip(sent).zip(&picks)).map(|((row, (at, crafts)), picks)| {
            let cell = &target.cells[at];
            let redacted = told.of(self.cells, cell, target);
            let known = |wish: &&Wish| **wish != Wish::Hidden;
            let new = |pick: &Pick| matches!(pick, Pick::Now(_));
            let some = (&crafts.picks[..], crafts.shots.as_deref());
            let view = SentView {
                state: row.now.view_drawn(row.base, picks, some, redacted),
                commands: Arc::new(self.commands(target, cell)),
                is_all: picks.iter().all(new)
                    && crafts.picks.iter().all(|pick| *pick == CraftPick::Now)
                    && crafts.shots.is_none()
                    && picks.len() == row.wishes.iter().filter(known).count(),
            };
            (at, view, crafts.places)
        });
        views.collect()
    }

    /// What the player is sent of each entity of a cell. `drawn` are the crafts whose bodies it
    /// is not sent.
    fn wishes(&self, target: &Target, cell: &TargetCell, drawn: &BTreeSet<SimId>) -> Vec<Wish> {
        let now = &self.cells[cell.now];
        let entities = &now.snapshot.entities;
        let eye = (now.frame.since(cell.eye.moved_steps)).apply_metres(cell.eye.at);
        (entities.iter())
            .map(|entity| {
                let id = entity.id;
                if Some(id) == target.body {
                    Wish::Always
                } else if target.hidden.contains(&id) {
                    Wish::Hidden
                } else if cell.goal == Goal::Hold
                    || cell.always.contains(&id)
                    || target.crossed.contains(&id)
                {
                    Wish::Always
                } else if drawn.contains(&id) {
                    Wish::Drawn
                } else {
                    let way = entity.position.iter().zip(eye);
                    Wish::Near(way.map(|(at, eye)| (at - eye) * (at - eye)).sum())
                }
            })
            .collect()
    }

    /// The commands that go with a cell: those of the characters there that the
    /// player may know of. With many seats it is only the player's own one.
    fn commands(&self, target: &Target, cell: &TargetCell) -> TickInput {
        let mut commands = TickInput::default();
        if self.many_seats {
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

/// The crafts of `rows` that keep the bodies which the player has.
fn only_drawn(rows: &[EntityPart], picks: &[CraftPick]) -> BTreeSet<SimId> {
    (rows.iter().zip(picks))
        .filter(|(_, pick)| matches!(pick, CraftPick::Drawn { .. }))
        .map(|(row, _)| row.id)
        .collect()
}

/// Whether the character of `seat` itself is hidden, while its player moves
/// another body.
fn hides_player(there: &Snapshot, seat: Seat, hidden: &BTreeSet<SimId>) -> bool {
    !hidden.is_empty()
        && (there.entities.iter())
            .any(|entity| entity.kind == EntityKind::Avatar(seat) && hidden.contains(&entity.id))
}
