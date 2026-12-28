//! Cells whose origin follows an entity, such as the inside of a ship that
//! flies through a space cell ([`FrameMotion::Anchored`]).
//!
//! The origin of a cell is the middle of its anchor. An area of the game that is the inside
//! of a ship has an origin of its own, and the record of the ship says where the ship is in
//! the area (`VehicleDef::body_of_inside`).

use std::collections::BTreeMap;

use collision::UNIT;
use sim_core::universe::{CellFrame, FrameMotion, Portal, RigidXform, frame_and_parents};
use sim_core::{CellId, CellKind, DetQuat, SimId};
use sim_world::craft::RigidState;

use crate::cell_world::CellWorld;
use crate::math::{Vec3, add, cross, scale};

type Frames = BTreeMap<CellId, CellFrame>;
type Cells = BTreeMap<CellId, CellWorld>;

/// Puts the origin of every anchored cell where its anchor is now. `homes` says
/// in which cell each entity is. The cell turns with its anchor when that is a
/// craft.
///
/// The origin is measured from the cell that the anchor is in, so it does not
/// matter which of the cells comes first. The portals between the two cells
/// move along. A cell without an anchor stays where it is from now on.
pub(crate) fn follow(
    frames: &mut Frames,
    portals: &mut [Portal],
    cells: &mut Cells,
    homes: &BTreeMap<SimId, CellId>,
) {
    let anchored: Vec<(CellFrame, SimId)> = (frames.values())
        .filter_map(|frame| Some((*frame, anchor(frame)?)))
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
