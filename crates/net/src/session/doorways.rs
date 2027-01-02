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
//!
//! The port of a station leads into an area at another place. The portal says the
//! way there (`Portal::way`), and the host's own rule says whether the character
//! has room behind it (`sim::interest::way_with_room`).

use std::sync::Arc;

use sim::interest::{goes_through, take_through, way_with_room};
use sim::math::{Vec3, sub};
use sim::{
    CellFrame, EntityState, Joint, Level, Portal, RigidXform, RuleBook, SimId, SimWorld, Snapshot,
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

/// Where the character goes.
struct Goes {
    /// The place in `Doorways::rooms` of the cell behind the doorway.
    to: usize,
    way: RigidXform,
    joint: Joint,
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
        let Some(goes) = self.goes(world.time_ms(), tick, own) else {
            return false;
        };
        let to = goes.to;
        let mut there = self.world(to, Some(goes.way.apply_metres(own.position)));
        let with_room = match (goes.joint, &mut there) {
            (Joint::Opening, Some(there)) => way_with_room(there, goes.way, own.position),
            _ => Some(goes.way),
        };
        let Some(way) = with_room else {
            // Something is in the way behind the opening. It can be gone in the next tick.
            self.rooms[to].left = there;
            return false;
        };
        let gained = match goes.joint {
            Joint::Frames => self.gained(tick, to, way, own.position),
            // The two sides of an opening do not move against each other.
            Joint::Opening => [0.0; 3],
        };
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

    /// How much faster the character is in the room `to` than in its own one, because the cells
    /// move against each other. It is at `at` in its own room, in metres.
    fn gained(&self, tick: u64, to: usize, way: RigidXform, at: Vec3) -> Vec3 {
        let [from_cell, to_cell] = [self.here, to].map(|room| self.rooms[room].spot.cell);
        let speed =
            |cell: Option<_>, at| cell.map_or([0.0; 3], |cell| self.ahead.velocity(tick, cell, at));
        let left = way.turn(speed(from_cell, at));
        sub(left, speed(to_cell, way.apply_metres(at)))
    }

    /// The room into which the character goes after `tick`, and the way there.
    fn goes(&self, now_ms: u64, tick: u64, own: &EntityState) -> Option<Goes> {
        let here = &self.rooms[self.here];
        if tick < self.rests_until || here.gates.is_empty() {
            return None;
        }
        let cell = here.spot.cell?;
        let frames = self.ahead.at(tick);
        let (target, gate) = here.gates.iter().find_map(|gate| {
            let gate = gate.placed(&frames)?;
            let target = goes_through(&gate, &frames, &here.level, cell, own, now_ms)?;
            Some((target, gate))
        })?;
        Some(Goes {
            to: (self.rooms.iter()).position(|room| room.spot.cell == Some(target))?,
            way: gate.way(&frames, cell)?,
            joint: gate.joint,
        })
    }
}
