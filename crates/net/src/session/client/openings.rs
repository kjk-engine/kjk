//! The doorways through which the player looks out of the shown cell (`Frame::doorways`), and those
//! that are shut (`Frame::shut_doorways`).
//!
//! The host tells the portals of each cell of the player's set (`Stay::portals`). The client works
//! out from them where each doorway is in the picture, and how the other cell lies behind it
//! (`sim::opening`). It uses the same frames at the same time as the pictures of the cells, so the
//! people in the other cell, its rooms and the doorway itself fit together.

use std::collections::BTreeMap;

use sim::{CellFrame, CellId, FrameMotion, Joint, Opening, Portal};

use super::super::spots::Spot;
use super::cells::Record;
use super::pictures::Known;

/// The doorways out of a cell, each list by rising number of their portals.
#[derive(Default)]
pub(super) struct Openings {
    pub open: Vec<Opening>,
    /// The other cell is still there, but nobody looks into it.
    pub shut: Vec<Opening>,
}

/// The doorways out of the cell of `view` at `us`.
pub(super) fn openings(records: &[Record], known: &Known<'_>, us: i64, view: Spot) -> Openings {
    let mut records = records.iter();
    let here = records.find(|record| view.cell == Some(record.cell));
    let Some((cell, stay)) = here.and_then(|record| Some((record.cell, record.stay.as_ref()?)))
    else {
        return Openings::default();
    };
    let placed = |portal: &Portal| {
        let other = portal.other_side(cell)?;
        let is_told = portal.joint == Joint::Opening;
        let frames = frames(known, (cell, view), other, us).or_else(|| {
            // The portal itself says how these two cells lie to each other.
            let roots = [cell, other].map(|cell| (cell, CellFrame::root(cell)));
            is_told.then(|| roots.into())
        })?;
        Some((portal.placed(&frames)?, frames))
    };
    let mut seen = Openings::default();
    for portal in &stay.portals {
        let Some((portal, frames)) = placed(portal) else {
            continue;
        };
        (seen.open).extend(sim::opening(&portal, &frames, cell));
        let shut = sim::shut_opening(&portal, &frames, cell);
        (seen.shut).extend(shut.filter(|opening| known.spot(opening.cell, us).is_some()));
    }
    for all in [&mut seen.open, &mut seen.shut] {
        all.sort_unstable_by_key(|opening| opening.portal);
    }
    seen
}

/// The frames of the shown `cell` and of `other` at `us`, one of them seen from the other one.
fn frames(
    known: &Known<'_>,
    (cell, view): (CellId, Spot),
    other: CellId,
    us: i64,
) -> Option<BTreeMap<CellId, CellFrame>> {
    let spot = known.spot(other, us)?;
    let way = known.way_between(spot, view, us)?;
    let frame = |cell: CellId, spot: Spot| {
        let newest = known.newest(cell)?;
        let alone = CellFrame {
            moved_steps: spot.moved_steps,
            ..CellFrame::root(cell)
        };
        Some((newest, alone))
    };
    let (here, here_alone) = frame(cell, view)?;
    let (there, there_alone) = frame(other, spot)?;
    // A doorway in the hull of a ship moves with the ship. So the frame of the ship's inside has to
    // say that it follows the ship, and no other frame may say so.
    let frames = match (here.parent == Some(other), there.parent == Some(cell)) {
        (true, _) => {
            let aboard = CellFrame {
                motion: here.motion,
                ..here_alone
            };
            [aboard.child_of(other, way.inverse())?, there_alone]
        }
        (_, is_aboard) => {
            let motion = match is_aboard {
                true => there.motion,
                false => FrameMotion::Fixed,
            };
            let beside = CellFrame {
                motion,
                ..there_alone
            };
            [here_alone, beside.child_of(cell, way)?]
        }
    };
    Some(frames.map(|frame| (frame.id, frame)).into())
}
