//! The doorways around the player's character, while the client moves it ahead
//! of the host.
//!
//! In a session with several active cells prediction steps a small world: the
//! character, and what is near it (`codec::CellRebuilt::near`). After each tick
//! the client asks the host's own rule whether the character goes through a
//! doorway (`sim::interest::goes_through`). If so, it makes a world of the cell
//! behind it, takes the character there, and goes on in that world.
//!
//! The host names the doorways that are open for this player
//! (`UniversePart::gates`). It knows when an enemy keeps the character. A cell
//! that the client did not load is no way out, because the host lets nobody
//! into it.
//!
//! The world of the other cell is made in the tick of the crossing, on the
//! thread that steps the ticks, and in a world that is not used any more. The
//! world that the character left stays, for the way back.

use std::sync::Arc;

use sim::interest::{goes_through, take_through};
use sim::math::sub;
use sim::{
    CellFrame, EntityState, Level, Portal, RigidXform, RuleBook, SimId, SimWorld, Snapshot,
    frame_xform,
};

use super::spots::{FramesAhead, Spot};
use crate::codec::CellRebuilt;

/// How many ticks the host waits before a character that crossed can cross
/// again.
pub(super) const REST: u64 = 4;

/// A cell that the character is in or can go to.
pub(super) struct Room {
    /// The newest frame of the cell.
    pub spot: Spot,
    pub made: CellRebuilt,
    pub level: Level,
    /// The open portals out of the cell, at rest (`Portal::at_rest`), in the
    /// host's order.
    pub gates: Vec<Portal>,
    /// The world of the cell when the character left it.
    pub left: Option<Box<SimWorld>>,
}

pub(super) struct Doorways {
    /// The character. None while the player only watches.
    pub own: Option<SimId>,
    pub ahead: FramesAhead,
    pub rooms: Vec<Room>,
    /// The place in `rooms` of the cell that the character is in.
    pub here: usize,
    /// The first tick at which the character can cross.
    pub rests_until: u64,
    pub rules: Arc<RuleBook>,
    pub spares: Spares,
}

/// Worlds that are not used any more. The next world is made in one of them.
pub(super) type Spares = Vec<Box<SimWorld>>;

/// The world of `snapshot`, in one of `spares` if that is possible. Things fall in it as in the
/// cell with the frame `frame`.
pub(super) fn world_of(
    snapshot: &Snapshot,
    (level, frame): (&Level, &CellFrame),
    rules: &Arc<RuleBook>,
    spares: &mut Spares,
) -> Option<Box<SimWorld>> {
    // A world that was in the level before needs less work.
    let id = level.id();
    let knows = spares.iter().position(|world| world.level().id() == id);
    let spare = knows.map(|at| spares.swap_remove(at));
    if let Some(mut world) = spare.or_else(|| spares.pop())
        && world.restore_from(snapshot, level).is_ok()
    {
        world.falls_as_in(frame);
        return Some(world);
    }
    let made = SimWorld::from_snapshot_with_rules(snapshot, level.clone(), rules.clone());
    let mut made = made.ok()?;
    made.falls_as_in(frame);
    Some(Box::new(made))
}

impl Doorways {
    /// The frame of the cell that the character is in.
    pub fn spot(&self) -> Spot {
        self.rooms[self.here].spot
    }

    /// The world of the cell that the character is in, as the host's snapshot
    /// has it.
    pub fn begin(&mut self) -> Option<Box<SimWorld>> {
        self.world(self.here, None)
    }

    /// The world of a room. `enters` is where the character arrives in it.
    fn world(&mut self, room: usize, enters: Option<[f32; 3]>) -> Option<Box<SimWorld>> {
        let room = &mut self.rooms[room];
        if let Some(left) = room.left.take() {
            return Some(left);
        }
        let few = (room.made).near(self.own, enters, room.spot.moved_steps);
        let place = (&room.level, &room.made.frame);
        let mut world = world_of(&few, place, &self.rules, &mut self.spares)?;
        world.set_cell_id(room.spot.cell?);
        Some(world)
    }

    /// Takes the character through a doorway after `tick`, if it goes through
    /// one. `own` is its state in `world`. Returns whether it went. `world` is
    /// then the world of the other cell.
    pub fn follow(&mut self, world: &mut Box<SimWorld>, tick: u64, own: &EntityState) -> bool {
        let Some((to, way)) = self.goes(world.time_ms(), tick, own) else {
            return false;
        };
        let [from_cell, to_cell] = [self.here, to].map(|room| self.rooms[room].spot.cell);
        let arrives = way.apply_metres(own.position);
        let speed =
            |cell: Option<_>, at| cell.map_or([0.0; 3], |cell| self.ahead.velocity(tick, cell, at));
        let left = way.turn(speed(from_cell, own.position));
        let gained = sub(left, speed(to_cell, arrives));
        let mut there = self.world(to, Some(arrives));
        let mut enter = |there: &mut Box<_>| take_through(world, there, own.id, way, gained);
        let went = there.as_mut().is_some_and(&mut enter);
        let Some(there) = there.filter(|_| went) else {
            // The host's snapshot of that cell has no room for the character.
            // It would not have any in the next tick either.
            self.rests_until = u64::MAX;
            return false;
        };
        self.rooms[self.here].left = Some(std::mem::replace(world, there));
        self.here = to;
        self.rests_until = tick + REST;
        true
    }

    /// The room into which the character goes after `tick`, and the way there.
    fn goes(&self, now_ms: u64, tick: u64, own: &EntityState) -> Option<(usize, RigidXform)> {
        let here = &self.rooms[self.here];
        if tick < self.rests_until || here.gates.is_empty() {
            return None;
        }
        let cell = here.spot.cell?;
        let frames = self.ahead.at(tick);
        let target = here.gates.iter().find_map(|gate| {
            let gate = gate.placed(&frames)?;
            goes_through(&gate, &frames, &here.level, cell, own, now_ms)
        })?;
        let room = (self.rooms.iter()).position(|room| room.spot.cell == Some(target))?;
        Some((room, frame_xform(&frames, cell, target)?))
    }
}
