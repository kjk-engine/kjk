//! Recordings of one cell, cut out of the recording of a whole universe.
//!
//! A server with many cells is hard to look into. [`UniverseRecording::alone`] replays its
//! recording once and makes a recording for one cell from it. That is a normal recording of a
//! universe that has only this cell, so everything that reads recordings can read it, and
//! nothing of the other cells has to be stepped again.
//!
//! A cell that is alone cannot know everything. A ship that arrives, a character that comes
//! through a portal and new numbers for entities come from the universe around it. When the
//! cell alone is not the same as the cell in the universe after a tick, the recording ends,
//! and another one begins with the cell as the universe had it. So each part is right in every
//! tick, and [`CellAlone::missing`] names the ticks that no part has.

use sim_core::CellId;

use crate::action::ActionRoute;
use crate::input::TickInput;
use crate::universe::Universe;
use crate::universe_io::{
    RecordedCellLifecycle, UniverseRecordedTick, UniverseRecording, begin_again, carry_out,
};
use crate::{Level, SnapshotHash, StepReason};

/// A cell that needs the others in every tick would begin a part in every tick. After a part
/// without a single tick the next one waits for one tick, then for two, and at most for this
/// many.
const LONGEST_WAIT: u64 = 64;

/// The recordings of one cell.
#[derive(Debug, Clone)]
pub struct CellAlone {
    pub cell: CellId,
    /// Each part goes on from the state at its beginning, and replays without the others.
    pub parts: Vec<UniverseRecording>,
    /// The ticks of the cell that are in no part, because something from outside of the cell
    /// changed it.
    pub missing: Vec<u64>,
}

impl CellAlone {
    /// How many ticks the parts have.
    pub fn ticks(&self) -> usize {
        self.parts.iter().map(|part| part.ticks.len()).sum()
    }
}

/// The part that is being made, and the universe with the cell alone.
struct Part {
    universe: Universe,
    recording: UniverseRecording,
}

impl Part {
    fn begin(
        whole: &mut Universe,
        cell: CellId,
        level_for_cell: &mut dyn FnMut(CellId) -> Level,
    ) -> Result<Self, String> {
        let head = whole.checkpoint().alone(cell).finish();
        let rules = whole.rules();
        Ok(Self {
            universe: begin_again(&head, &rules, level_for_cell)?,
            recording: UniverseRecording::from_head(head).with_rules(rules),
        })
    }

    /// Does a tick again. The answer is false when the cell is not `wanted` after it. The tick
    /// is then not in the recording.
    fn step(
        &mut self,
        tick: UniverseRecordedTick,
        cell: CellId,
        wanted: SnapshotHash,
        level_for_cell: &mut dyn FnMut(CellId) -> Level,
    ) -> bool {
        for change in &tick.lifecycle {
            if carry_out(&mut self.universe, change, level_for_cell).is_err() {
                return false;
            }
        }
        let step = (self.universe).step(tick.tick, &tick.input, tick.msec, StepReason::Replay);
        let is_same = step.cell_hash(cell) == Some(wanted) && step.snapshots.len() == 1;
        if is_same {
            (self.recording).push_tick(tick.tick, tick.msec, tick.input, tick.lifecycle, &step);
        }
        is_same
    }
}

impl UniverseRecording {
    /// Replays the whole recording and makes one of `cell` alone from it.
    ///
    /// It is an error when the recording itself does not replay, or when it never has the cell.
    pub fn alone(
        &self,
        cell: CellId,
        mut level_for_cell: impl FnMut(CellId) -> Level,
    ) -> Result<CellAlone, String> {
        let level_for_cell: &mut dyn FnMut(CellId) -> Level = &mut level_for_cell;
        let mut whole = begin_again(&self.initial_head, &self.rules, level_for_cell)?;
        let mut made = CellAlone {
            cell,
            parts: Vec::new(),
            missing: Vec::new(),
        };
        let mut part = None;
        // How long the next part waits, and after which tick it begins.
        let (mut wait, mut from) = (0, 0);
        if whole.cell(cell).is_some() {
            part = Some(Part::begin(&mut whole, cell, level_for_cell)?);
        }
        for tick in &self.ticks {
            let own = part.is_some().then(|| of_cell(tick, &whole, cell));
            tick.repeat(&mut whole, level_for_cell)?;
            let Some(there) = tick.step3_deltas.get(&cell) else {
                made.end(part.take());
                continue;
            };
            let is_same = match (&mut part, own) {
                (Some(part), Some(own)) => part.step(own, cell, there.cell_hash, level_for_cell),
                _ => false,
            };
            if is_same {
                wait = 0;
                continue;
            }
            made.missing.push(tick.tick);
            if let Some(ended) = part.take() {
                wait = match ended.recording.ticks.is_empty() {
                    true => (wait * 2).clamp(1, LONGEST_WAIT),
                    false => 0,
                };
                from = tick.tick + wait;
                made.end(Some(ended));
            }
            if tick.tick >= from {
                part = Some(Part::begin(&mut whole, cell, level_for_cell)?);
            }
        }
        made.end(part);
        match made.parts.is_empty() && made.missing.is_empty() {
            true => Err(format!("the recording has no tick of the cell {}", cell.0)),
            false => Ok(made),
        }
    }
}

impl CellAlone {
    fn end(&mut self, part: Option<Part>) {
        let recording = part.map(|part| part.recording);
        (self.parts).extend(recording.filter(|recording| !recording.ticks.is_empty()));
    }
}

/// What of `tick` is about `cell`. `whole` is the universe before the tick.
fn of_cell(tick: &UniverseRecordedTick, whole: &Universe, cell: CellId) -> UniverseRecordedTick {
    let home = |seat| whole.seat_cell(seat).unwrap_or(whole.primary_cell());
    let mut input = TickInput::default();
    for (seat, command) in tick.input.iter().filter(|(seat, _)| home(*seat) == cell) {
        input.insert(seat, *command);
    }
    for (seat, lag) in tick.input.views().filter(|(seat, _)| home(*seat) == cell) {
        input.set_view_lag(seat, lag);
    }
    for (seat, action) in tick.input.actions() {
        let is_here = match action.route(home(*seat), &|id| whole.entity_cell(id)) {
            ActionRoute::Universe => true,
            ActionRoute::TargetCell(target) => target == cell,
            ActionRoute::SeatCell => home(*seat) == cell,
        };
        if is_here {
            input.act(*seat, action.clone());
        }
    }
    let has = |ship| whole.entity_cell(ship) == Some(cell);
    let is_here = |change: &&RecordedCellLifecycle| match change {
        RecordedCellLifecycle::RebaseFrame { cell: of, .. }
        | RecordedCellLifecycle::RefuseModule { cell: of } => *of == cell,
        RecordedCellLifecycle::HandOff { lead: ship, .. }
        | RecordedCellLifecycle::InterruptTravel { ship } => has(*ship),
        RecordedCellLifecycle::AddCharacter { new, .. } => new.cell == cell,
        RecordedCellLifecycle::RefuseNamedModule { .. } => true,
        RecordedCellLifecycle::ActivateCell { .. }
        | RecordedCellLifecycle::DemoteCell { .. }
        | RecordedCellLifecycle::DiscardCell { .. }
        | RecordedCellLifecycle::TakeIn { .. }
        | RecordedCellLifecycle::TurnDown { .. } => false,
    };
    UniverseRecordedTick {
        tick: tick.tick,
        msec: tick.msec,
        input,
        lifecycle: tick.lifecycle.iter().filter(is_here).cloned().collect(),
        step3_deltas: Default::default(),
        leased: false,
        universe_hash: tick.universe_hash,
    }
}
