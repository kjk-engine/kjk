//! Cells whose origin follows an entity, such as the inside of a ship that
//! flies through a space cell ([`FrameMotion::Anchored`]).
//!
//! The origin of a cell is the middle of its anchor. An area of the game that is the inside
//! of a ship has an origin of its own, and the record of the ship says where the ship is in
//! the area (`VehicleDef::body_of_inside`).

use std::collections::BTreeMap;

use collision::UNIT;
use sim_core::quat;
use sim_core::universe::{
    CellFrame, FrameForces, FrameMotion, MOST_FRAMES_ABOVE, Portal, RigidXform, frame_and_parents,
};
use sim_core::{CellId, CellKind, DetQuat, InternId, SimId};
use sim_world::craft::RigidState;

use crate::cell_world::CellWorld;
use crate::math::{Vec3, add, cross, scale, sub};

type Frames = BTreeMap<CellId, CellFrame>;
type Cells = BTreeMap<CellId, CellWorld>;

/// Puts the origin of every anchored cell where its anchor is now. `homes` says
/// in which cell each entity is. The cell turns with its anchor when that is a
/// craft.
///
/// The origin is measured from the cell that the anchor is in, so it does not
/// matter which of the cells comes first. The portals between the two cells
/// move along. A cell without an anchor stays where it is from now on.
///
/// A ship can be stored together with the area that it stands in. Its room is one of `rooms`, the
/// cells that the universe made for the insides of ships. Such a room stays anchored then, so that it
/// is still the room of this ship when the area is back. Open space remembers this in another way,
/// because its ships also bring it back (`Asleep::followers`).
pub(crate) fn follow(
    frames: &mut Frames,
    portals: &mut [Portal],
    cells: &mut Cells,
    homes: &BTreeMap<SimId, CellId>,
    rooms: &BTreeMap<CellId, InternId>,
) {
    let is_stored = |frame: &CellFrame, entity: SimId| {
        let FrameMotion::Anchored { cell, .. } = frame.motion else {
            return false;
        };
        let is_area = (frames.get(&cell)).is_some_and(|home| home.kind != CellKind::Space);
        let is_away = is_area && !cells.contains_key(&cell) && !homes.contains_key(&entity);
        is_away && rooms.contains_key(&frame.id)
    };
    let anchored: Vec<(CellFrame, SimId)> = (frames.values())
        .filter_map(|frame| Some((*frame, anchor(frame)?)))
        .filter(|(frame, entity)| !is_stored(frame, *entity))
        .collect();
    for (frame, entity) in anchored {
        let there = (homes.get(&entity))
            .and_then(|&home| Some((home, place(frames, cells, (home, entity), frame)?)));
        let now = there.map_or(
            CellFrame {
                motion: FrameMotion::Fixed,
                ..frame
            },
            |(_, there)| there,
        );
        frames.insert(frame.id, now);
        for portal in (portals.iter_mut()).filter(|portal| portal.joins(frame.id)) {
            match (frame.parent, there) {
                (Some(from), Some((home, _))) => {
                    portal.go_along(from, home);
                    portal.ride(frames);
                }
                // A frame that had no parent was just added, with its portals
                // where they belong. Those of a cell that stays where it is
                // stay there too.
                _ => {
                    portal.settle(frames);
                }
            }
        }
    }
}

/// Whether `cell` moves with `entity`, because its origin follows it, or
/// because it is measured from such a cell. The entity can never go in there.
pub(crate) fn moves(frames: &Frames, entity: SimId, cell: CellId) -> bool {
    frame_and_parents(frames, cell).any(|frame| anchor(frame) == Some(entity))
}

/// Whether `entity` can go into `cell`. It cannot when the cell moves with it, or when a cell
/// that moves with it would have too many frames above it.
pub(crate) fn lets_in(frames: &Frames, entity: SimId, cell: CellId) -> bool {
    let above = frame_and_parents(frames, cell).count();
    let fits = |one: &CellId| {
        let mut chain = frame_and_parents(frames, *one);
        let below = chain.position(|frame| anchor(frame) == Some(entity));
        below.is_none_or(|below| above + below <= MOST_FRAMES_ABOVE)
    };
    !moves(frames, entity, cell) && frames.keys().all(fits)
}

fn anchor(frame: &CellFrame) -> Option<SimId> {
    match frame.motion {
        FrameMotion::Anchored { entity, .. } => Some(entity),
        FrameMotion::Fixed => None,
    }
}

/// `frame` with its origin at `entity`, which is in the cell `home`. The origin
/// cannot follow an entity that is gone or dead, one in a cell that is not
/// active, or one in a cell that is measured from `frame` itself.
fn place(
    frames: &Frames,
    cells: &mut Cells,
    (home, entity): (CellId, SimId),
    frame: CellFrame,
) -> Option<CellFrame> {
    if frame_and_parents(frames, home).any(|above| above.id == frame.id) {
        return None;
    }
    let there = CellFrame {
        parent: Some(home),
        motion: FrameMotion::Anchored { cell: home, entity },
        ..frame
    };
    let cell = cells.get_mut(&home)?;
    if let Some(body) = body_of(&frame, cell, entity) {
        return there.at_craft(body.pos, body.rot);
    }
    let state = cell.entity(entity)?;
    let dead = state.fighter.is_some_and(|fighter| fighter.dead());
    let millimetres = |metres: f32| (f64::from(metres) * 1_000.0).round() as i64;
    let there = CellFrame {
        origin_mm: state.position.map(millimetres),
        ..there
    };
    there.checked().ok().filter(|_| !dead)
}

/// The body that the cell of `frame` moves with, when its anchor `entity` is a craft in
/// `cell`. It has the origin and the axes of the frame.
fn body_of(frame: &CellFrame, cell: &mut CellWorld, entity: SimId) -> Option<RigidState> {
    let craft = cell.craft_body(entity)?;
    if frame.kind != CellKind::Interior {
        return Some(craft.body);
    }
    let vehicle = cell.sim().level().vehicles().vehicle(craft.class);
    Some(vehicle.map_or(craft.body, |vehicle| vehicle.body_of_inside(&craft.body)))
}

/// How something moves through the universe, along the axes of a cell.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Moving {
    /// Metres per second.
    pub velocity: Vec3,
    /// Radians per second about each axis.
    pub spin: Vec3,
}

/// How an anchored cell moves through the cell that its anchor is in: its
/// linear velocity in the parent cell's axes, its spin about its own axes, and
/// the transform into its own frame for tangential `ω × r` doorway velocity.
#[derive(Debug, Clone, Copy)]
pub(crate) struct DoorSpeed {
    velocity: Vec3,
    spin: Vec3,
    rot: DetQuat,
    into_local: RigidXform,
}

impl DoorSpeed {
    /// How fast the doorway moves at `at_units` (in the parent cell's sim
    /// units), in sim units per second along the parent cell's axes.
    pub(crate) fn at_units(&self, at_units: Vec3) -> Vec3 {
        let speed_m_s = if self.spin == [0.0; 3] {
            self.velocity
        } else {
            let local_r = self.into_local.apply_metres(scale(at_units, UNIT));
            add(self.velocity, self.rot.turn_f32(cross(self.spin, local_r)))
        };
        scale(speed_m_s, 1.0 / UNIT)
    }
}

/// How fast each cell with an anchor moves through the cell that the anchor is
/// in. The doorway between the two moves with the anchor, including tangential
/// `ω × r` velocity when the anchor is a spinning craft. The key is the
/// anchor's cell and then the cell that follows it.
pub(crate) fn speeds(frames: &Frames, cells: &mut Cells) -> BTreeMap<[CellId; 2], DoorSpeed> {
    let speed = |frame: &CellFrame| {
        let FrameMotion::Anchored { cell, entity } = frame.motion else {
            return None;
        };
        let parent = cells.get_mut(&cell)?;
        let (velocity, spin) = match body_of(frame, parent, entity) {
            Some(body) => (body.vel, body.spin),
            None => (parent.entity(entity)?.velocity, [0.0; 3]),
        };
        Some((
            [cell, frame.id],
            DoorSpeed {
                velocity,
                spin,
                rot: frame.rot,
                into_local: frame.way_to_parent().inverse(),
            },
        ))
    };
    frames.values().filter_map(speed).collect()
}

/// How each frame with forces moves through the cell that its anchor is in, along the axes of
/// that cell. The spin is about the axes of the frame.
pub(crate) type Movements = BTreeMap<CellId, (CellId, Moving)>;

/// The movements of the frames whose people feel something.
pub(crate) fn movements(frames: &Frames, cells: &mut Cells) -> Movements {
    let moves = |frame: &CellFrame| {
        let FrameMotion::Anchored { cell, entity } = frame.motion else {
            return None;
        };
        let parent = cells.get_mut(&cell)?;
        let (velocity, spin) = match body_of(frame, parent, entity) {
            Some(body) => (body.vel, body.spin),
            None => (parent.entity(entity)?.velocity, [0.0; 3]),
        };
        Some((frame.id, (cell, Moving { velocity, spin })))
    };
    let feel = frames.values().filter(|frame| frame.forces.is_some());
    feel.filter_map(moves).collect()
}

/// Works out what the people in each frame with forces feel after a tick of `seconds`.
/// `before` is what `movements` gave at the beginning of the tick. A frame inside of another
/// one that has forces too feels what happens to both.
pub(crate) fn note_forces(
    frames: &mut Frames,
    cells: &mut Cells,
    before: &Movements,
    seconds: f32,
) {
    let now = movements(frames, cells);
    let mut feel: Vec<(usize, CellId)> = (frames.values())
        .filter(|frame| frame.forces.is_some())
        .map(|frame| (frame_and_parents(frames, frame.id).count(), frame.id))
        .collect();
    // The outer frames come first.
    feel.sort_unstable();
    for (_, cell) in feel {
        let frame = frames[&cell];
        let (velocity, gains, spin) = match (before.get(&cell), now.get(&cell)) {
            (then, Some((home, now))) => {
                // Who goes into another cell has another speed there, but nobody feels that.
                let then = then.filter(|(from, _)| from == home);
                let gains = then.map_or([0.0; 3], |(_, then)| {
                    scale(sub(now.velocity, then.velocity), 1.0 / seconds)
                });
                (now.velocity, gains, now.spin)
            }
            _ => Default::default(),
        };
        let outer = (frame.parent)
            .and_then(|parent| frames.get(&parent)?.forces)
            .unwrap_or_else(FrameForces::default);
        let (turns, at) = (outer.spin(), frame.way_to_parent().apply_metres([0.0; 3]));
        let around = quat::cross(turns, quat::cross(turns, at.map(f64::from)));
        let aside = quat::cross(turns, velocity.map(f64::from));
        let speeds_up = outer.acceleration();
        let all: [f64; 3] = std::array::from_fn(|axis| {
            speeds_up[axis] + f64::from(gains[axis]) + around[axis] + 2.0 * aside[axis]
        });
        let into = frame.rot.inverse();
        let turns = into.turn(turns);
        let forces = FrameForces::of(
            into.turn(all),
            std::array::from_fn(|axis| turns[axis] + f64::from(spin[axis])),
        );
        frames
            .entry(cell)
            .and_modify(|frame| frame.forces = Some(forces));
    }
}

/// How the point `at` of `cell`, in metres, moves through the universe when it
/// stands still in the cell. The answer is along the axes of the cell. The cell
/// moves like its anchor, plus the cell that the anchor is in.
pub(crate) fn moving(
    frames: &Frames,
    cells: &mut Cells,
    homes: &BTreeMap<SimId, CellId>,
    place: (CellId, Vec3),
) -> Moving {
    moving_with(frames, place, |frame| {
        let entity = anchor(frame)?;
        let cell = cells.get_mut(homes.get(&entity)?)?;
        Some(match body_of(frame, cell, entity) {
            Some(body) => Moving {
                velocity: body.vel,
                spin: body.spin,
            },
            None => Moving {
                velocity: cell.entity(entity)?.velocity,
                spin: [0.0; 3],
            },
        })
    })
}

/// The same when `of` tells how the origin of a frame moves with its anchor. The velocity is
/// along the axes of the cell that the anchor is in, and the spin is about the axes of the
/// frame. A client calls this too, for the cells that it moves ahead of the host.
pub fn moving_with(
    frames: &Frames,
    (cell, at): (CellId, Vec3),
    mut of: impl FnMut(&CellFrame) -> Option<Moving>,
) -> Moving {
    let mut above = at;
    let chain: Vec<(&CellFrame, Vec3)> = (frame_and_parents(frames, cell))
        .map(|frame| {
            let here = above;
            above = frame.way_to_parent().apply_metres(here);
            (frame, here)
        })
        .collect();
    (chain.into_iter().rev()).fold(Moving::default(), |parent, (frame, at)| {
        let into = frame.rot.inverse();
        let Moving { velocity, spin } = of(frame).unwrap_or_else(Moving::default);
        Moving {
            // A point away from the middle of a ship that turns is faster.
            velocity: add(
                into.turn_f32(add(parent.velocity, velocity)),
                cross(spin, at),
            ),
            spin: add(into.turn_f32(parent.spin), spin),
        }
    })
}
