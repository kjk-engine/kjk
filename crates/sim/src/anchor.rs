//! Cells whose origin follows an entity, such as the inside of a ship that
//! flies through a space cell ([`FrameMotion::Anchored`]).

use std::collections::BTreeMap;

use collision::UNIT;
use sim_core::universe::{CellFrame, FrameMotion, Portal, RigidXform, frame_and_parents};
use sim_core::{CellId, SimId};

use crate::cell_world::CellWorld;
use crate::math::{Vec3, add, scale};

type Frames = BTreeMap<CellId, CellFrame>;
type Cells = BTreeMap<CellId, CellWorld>;

/// Puts the origin of every anchored cell where its anchor is now, to the
/// nearest millimetre. `homes` says in which cell each entity is.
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
    let anchored: Vec<(CellId, SimId)> = (frames.values())
        .filter_map(|frame| Some((frame.id, anchor(frame)?)))
        .collect();
    for (id, entity) in anchored {
        let found = (homes.get(&entity))
            .and_then(|&home| Some((home, place(frames, cells, (home, entity), id)?)));
        let Some(frame) = frames.get_mut(&id) else {
            continue;
        };
        let way = found.and_then(|(_, at_mm)| {
            let there = CellFrame {
                origin_mm: at_mm,
                ..*frame
            };
            RigidXform::between(frame.origin_mm, there.checked().ok()?.origin_mm)
        });
        let (Some((home, at_mm)), Some(way)) = (found, way) else {
            frame.motion = FrameMotion::Fixed;
            continue;
        };
        // A frame that had no parent was just added, with its portals where
        // they belong.
        if let Some(from) = frame.parent {
            for portal in portals.iter_mut().filter(|portal| portal.joins(id)) {
                portal.move_box(from, home, way);
            }
        }
        frame.motion = FrameMotion::Anchored { cell: home, entity };
        frame.parent = Some(home);
        frame.origin_mm = at_mm;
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

/// Where `entity` is in the cell `home`, in millimetres. The origin of `id`
/// cannot follow an entity that is gone or dead, one in a cell that is not
/// active, or one in a cell that is measured from `id` itself.
fn place(
    frames: &Frames,
    cells: &mut Cells,
    (home, entity): (CellId, SimId),
    id: CellId,
) -> Option<[i64; 3]> {
    if frame_and_parents(frames, home).any(|frame| frame.id == id) {
        return None;
    }
    let state = cells.get_mut(&home)?.entity(entity)?;
    let dead = state.fighter.is_some_and(|fighter| fighter.dead());
    let millimetres = |metres: f32| (f64::from(metres) * 1_000.0).round() as i64;
    (!dead).then(|| state.position.map(millimetres))
}

/// How fast each cell with an anchor moves through the cell that the anchor is
/// in, in sim units per second. The doorway between the two is as fast. The key
/// is the anchor's cell and then the cell that follows it.
pub(crate) fn speeds(frames: &Frames, cells: &mut Cells) -> BTreeMap<[CellId; 2], Vec3> {
    let speed = |frame: &CellFrame| {
        let FrameMotion::Anchored { cell, entity } = frame.motion else {
            return None;
        };
        let anchor = cells.get_mut(&cell)?.entity(entity)?;
        Some(([cell, frame.id], scale(anchor.velocity, 1.0 / UNIT)))
    };
    frames.values().filter_map(speed).collect()
}

/// How fast the origin of `cell` moves through the universe, in metres per
/// second. It is as fast as its anchor, plus the cell that the anchor is in.
pub(crate) fn velocity(
    frames: &Frames,
    cells: &mut Cells,
    homes: &BTreeMap<SimId, CellId>,
    cell: CellId,
) -> Vec3 {
    (frame_and_parents(frames, cell).filter_map(anchor))
        .filter_map(|entity| cells.get_mut(homes.get(&entity)?)?.entity(entity))
        .fold([0.0; 3], |sum, anchor| add(sum, anchor.velocity))
}
