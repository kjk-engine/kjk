//! In which frame a client's places are, and the way from one frame to another
//! at a tick that the client predicts.
//!
//! A cell can move through its parent, such as the inside of a ship that flies
//! through space, and the origin of a cell can be moved. So a place says
//! little without its cell and without how far the cell's origin had been
//! moved ([`Spot`]). The way between the frames of two cells changes with the
//! tick. The client knows it for the ticks of the host's snapshots. For later
//! ticks it moves each cell on as fast as the cell's anchor flew
//! ([`FramesAhead`]).

use std::collections::BTreeMap;
use std::sync::Arc;

use sim::math::{Vec3, add};
use sim::{CellFrame, CellId, FrameMotion, Rebase, RigidXform, Snapshot, TickRate, frame_xform};

use super::cells_msg::MAX_CELLS;
use super::clock::time_us;
use crate::codec::{CellRebuilt, ClientRing};

/// The frame that places are in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Spot {
    /// None in a session of the classic form, which has one frame.
    pub cell: Option<CellId>,
    /// `CellFrame::moved_steps` of the cell.
    pub moved_steps: [i32; 3],
}

impl Spot {
    pub fn of(frame: &CellFrame) -> Spot {
        Spot {
            cell: Some(frame.id),
            moved_steps: frame.moved_steps,
        }
    }

    /// The way to this frame from the same cell's frame when its origin had
    /// been moved by `then`.
    pub fn since(&self, then: [i32; 3]) -> RigidXform {
        let frame = CellFrame {
            moved_steps: self.moved_steps,
            ..CellFrame::root(CellId::ROOT)
        };
        frame.since(then)
    }
}

/// A snapshot and the frame that its places are in.
#[derive(Debug, Clone)]
pub(super) struct Framed {
    pub spot: Spot,
    pub snapshot: Arc<Snapshot>,
}

#[cfg(feature = "probes")]
impl From<Arc<Snapshot>> for Framed {
    /// A snapshot of a session with one cell.
    fn from(snapshot: Arc<Snapshot>) -> Framed {
        Framed {
            spot: Spot::default(),
            snapshot,
        }
    }
}

/// `snapshot` moved along `way`.
pub(super) fn moved(snapshot: &Arc<Snapshot>, way: RigidXform) -> Arc<Snapshot> {
    if way == RigidXform::IDENTITY {
        return snapshot.clone();
    }
    let mut there = (**snapshot).clone();
    there.rebase(way);
    Arc::new(there)
}

/// A cell of the player's set as the newest snapshots show it.
#[derive(Debug, Clone, Copy)]
struct Ahead {
    /// The cell's newest frame, with its origin where it was at `tick`.
    frame: CellFrame,
    tick: u64,
    /// How fast the anchor of the cell moves, in metres per second.
    velocity: Vec3,
}

/// Where the cells of the player's set are at the ticks after the newest
/// snapshots.
#[derive(Debug, Clone, Default)]
pub(super) struct FramesAhead {
    rate: TickRate,
    cells: Vec<Ahead>,
}

impl FramesAhead {
    /// `rings` are the snapshots of the cells.
    pub fn of(rate: TickRate, rings: &[(CellId, &ClientRing<CellRebuilt>)]) -> FramesAhead {
        let ring = |cell| {
            let mut rings = rings.iter();
            rings.find(|(id, _)| *id == cell).map(|(_, ring)| *ring)
        };
        // The cell at the tick of `made`, if the frame of its parent is known
        // at that tick too. The origin is measured from the parent.
        let ahead = |made: &CellRebuilt, newest: &CellFrame| {
            let mut to_newest = RigidXform::IDENTITY;
            let mut velocity = Vec3::default();
            if let Some(parent) = made.frame.parent {
                let parents = ring(parent)?;
                let there = parents.get(made.state.tick)?;
                to_newest = (parents.newest()?.frame).since(there.frame.moved_steps);
                if let FrameMotion::Anchored { entity, .. } = made.frame.motion
                    && let Some((_, anchor)) = there.newest(entity)
                    && anchor.velocity.iter().all(|speed| speed.is_finite())
                {
                    velocity = anchor.velocity;
                }
            }
            let origin = RigidXform {
                delta_mm: made.frame.origin_mm,
            };
            let own = newest.since(made.frame.moved_steps).inverse();
            let origin = origin.checked_then(own)?.checked_then(to_newest)?;
            Some(Ahead {
                frame: CellFrame {
                    origin_mm: origin.delta_mm,
                    moved_steps: newest.moved_steps,
                    ..made.frame
                },
                tick: made.state.tick,
                velocity,
            })
        };
        let cells = rings.iter().filter_map(|(_, ring)| {
            let newest = &ring.newest()?.frame;
            (ring.before(u64::MAX)).find_map(|made| ahead(made, newest))
        });
        FramesAhead {
            rate,
            cells: cells.collect(),
        }
    }

    /// The frames of the cells at `tick`. A cell so far away that its origin
    /// does not fit is left out.
    pub fn at(&self, tick: u64) -> BTreeMap<CellId, CellFrame> {
        let there = |ahead: &Ahead| {
            let us = time_us(self.rate, tick) - time_us(self.rate, ahead.tick);
            let mut frame = ahead.frame;
            for (mm, speed) in frame.origin_mm.iter_mut().zip(ahead.velocity) {
                let way = f64::from(speed) * us as f64 / 1000.0;
                *mm = mm.saturating_add(way.round() as i64);
            }
            Some((frame.id, frame.checked().ok()?))
        };
        self.cells.iter().filter_map(there).collect()
    }

    /// The way from the frame `from` to the frame `to` at `tick`.
    pub fn way(&self, from: Spot, to: Spot, tick: u64) -> Option<RigidXform> {
        if from.cell == to.cell {
            return Some(to.since(from.moved_steps));
        }
        let frames = self.at(tick);
        let newest = |spot: Spot| Some(frames.get(&spot.cell?)?.since(spot.moved_steps));
        newest(from)?
            .checked_then(frame_xform(&frames, from.cell?, to.cell?)?)?
            .checked_then(newest(to)?.inverse())
    }

    /// How fast the origin of `cell` moves through the universe, in metres per
    /// second.
    pub fn speed(&self, cell: CellId) -> Vec3 {
        let find = |cell| self.cells.iter().find(|ahead| ahead.frame.id == cell);
        let parents = std::iter::successors(find(cell), |ahead| find(ahead.frame.parent?));
        // More parents than cells would go in a circle.
        let parents = parents.take(MAX_CELLS);
        parents.fold(Vec3::default(), |sum, ahead| add(sum, ahead.velocity))
    }
}
