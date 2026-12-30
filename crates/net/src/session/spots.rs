//! In which frame a client's places are, and the way from one frame to another
//! at a tick that the client predicts.
//!
//! A cell can move through its parent, such as the inside of a ship that flies
//! through space, and the origin of a cell can be moved. So a place says
//! little without its cell and without how far the cell's origin had been
//! moved ([`Spot`]). The way between the frames of two cells changes with the
//! tick. The client knows it for the ticks of the host's snapshots. For later
//! ticks it moves each cell on as fast as the cell's anchor flew, and turns it as
//! fast as the anchor turned ([`FramesAhead`]).
//!
//! An area behind the port of a station is not where the station is. There the
//! portal itself says how the two cells lie to each other ([`Joints`]).

use std::collections::BTreeMap;
use std::sync::Arc;

use sim::interest::{Moving, moving_with};
use sim::math::Vec3;
use sim::{
    CellFrame, CellId, FrameMotion, Portal, Rebase, RigidXform, SimId, Snapshot, TickRate,
    frame_xform,
};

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

/// The ways between cells that an opening joins (`sim::Joint::Opening`), each between the two
/// frames as they were before their origins ever moved. The first cell of a pair has the smaller
/// number.
///
/// A way stays known after its portal is gone, as long as the client has both cells. The pictures
/// show an older time than the portals, and somebody can still be on the way through.
#[derive(Debug, Clone, Default)]
pub(super) struct Joints(BTreeMap<[CellId; 2], RigidXform>);

impl Joints {
    /// Learns the ways of `portals`, which are at rest (`Portal::at_rest`).
    pub fn learn(&mut self, portals: &[Portal]) {
        for portal in portals {
            let (a, b) = (portal.spec.cell_a, portal.spec.cell_b);
            let pair = [a.min(b), a.max(b)];
            if let Some(way) = portal.own_way_at_rest(pair[0]) {
                self.0.insert(pair, way);
            }
        }
    }

    /// The ways of openings for a check. Each one leads from the first cell to the second one.
    #[cfg(feature = "probes")]
    pub fn of(ways: &[(CellId, CellId, RigidXform)]) -> Joints {
        let sorted = |&(from, to, way): &(CellId, CellId, RigidXform)| match from < to {
            true => ([from, to], way),
            false => ([to, from], way.inverse()),
        };
        Joints(ways.iter().map(sorted).collect())
    }

    /// The client does not have `cell` any more.
    pub fn forget(&mut self, cell: CellId) {
        self.0.retain(|pair, _| !pair.contains(&cell));
    }

    /// The way from the cell `from` to the cell `to`, if an opening joins them.
    pub fn way(&self, from: CellId, to: CellId) -> Option<RigidXform> {
        let way = *self.0.get(&[from.min(to), from.max(to)])?;
        Some(match from < to {
            true => way,
            false => way.inverse(),
        })
    }

    /// The cells that an opening joins to `cell`.
    pub fn joined(&self, cell: CellId) -> impl Iterator<Item = CellId> {
        let pairs = self.0.keys().filter(move |pair| pair.contains(&cell));
        pairs.map(move |[a, b]| if *a == cell { *b } else { *a })
    }

    fn between(&self, from: Spot, to: Spot) -> Option<RigidXform> {
        let way = self.way(from.cell?, to.cell?)?;
        let first = |cell| Spot {
            cell,
            moved_steps: [0; 3],
        };
        (first(from.cell).since(from.moved_steps))
            .then(way)?
            .then(to.since([0; 3]))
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
    /// How the anchor of the cell moves through the cell that it is in.
    moves: Moving,
}

/// The origin of a cell is at most so far from the middle of a ship that is the same place, in
/// metres. The two are rounded in different ways.
const SAME_PLACE_M: f64 = 0.01;

/// How the origin of `frame` moves with its anchor `entity`, which is in `there`. A craft turns
/// with its cell, and no other entity does. The origin of an area of the game that is the inside
/// of a ship is not the middle of the ship.
fn moves(there: &CellRebuilt, frame: &CellFrame, entity: SimId) -> Option<Moving> {
    // A craft that the player only sees has an old body in the snapshot of the host.
    let crafts = &there.shown.crafts;
    let craft = crafts.binary_search_by_key(&entity, |(id, _)| *id).ok();
    let moves = match craft.and_then(|at| crafts[at].1.body) {
        Some(craft) => {
            let origin: [f64; 3] = std::array::from_fn(|axis| {
                frame.origin_mm[axis] as f64 / 1e3 + f64::from(frame.origin_um[axis]) / 1e6
            });
            let middle = craft.body.pos.metres();
            let is_near = |axis: usize| (origin[axis] - middle[axis]).abs() < SAME_PLACE_M;
            let is_same = (0..3).all(is_near) && frame.rot == craft.body.rot;
            let (velocity, spin) = match is_same {
                true => (craft.body.vel, craft.body.spin),
                false => craft.body.moving_at(origin, frame.rot),
            };
            Moving { velocity, spin }
        }
        None => Moving {
            velocity: there.newest(entity)?.1.velocity,
            spin: Vec3::default(),
        },
    };
    let is_finite = |parts: Vec3| parts.iter().all(|part| part.is_finite());
    (is_finite(moves.velocity) && is_finite(moves.spin)).then_some(moves)
}

/// Where the cells of the player's set are at the ticks after the newest
/// snapshots.
#[derive(Debug, Clone, Default)]
pub(super) struct FramesAhead {
    rate: TickRate,
    cells: Vec<Ahead>,
    joints: Joints,
}

impl FramesAhead {
    /// `rings` are the snapshots of the cells, and `joints` the ways of the openings between them.
    pub fn of(
        rate: TickRate,
        rings: &[(CellId, &ClientRing<CellRebuilt>)],
        joints: &Joints,
    ) -> FramesAhead {
        let ring = |cell| {
            let mut rings = rings.iter();
            rings.find(|(id, _)| *id == cell).map(|(_, ring)| *ring)
        };
        // The cell at the tick of `made`, if the frame of its parent is known
        // at that tick too. The origin is measured from the parent.
        let ahead = |made: &CellRebuilt, newest: &CellFrame| {
            let mut frame = made.frame;
            let mut moving = Moving::default();
            if let Some(parent) = frame.parent {
                let parents = ring(parent)?;
                let there = parents.get(made.state.tick)?;
                if let FrameMotion::Anchored { entity, .. } = frame.motion {
                    moving = moves(there, &frame, entity).unwrap_or_else(Moving::default);
                }
                frame.follow_parent((parents.newest()?.frame).since(there.frame.moved_steps))?;
            }
            let then = frame.moved_steps;
            let mut steps = [0; 3];
            for (axis, step) in steps.iter_mut().enumerate() {
                *step = newest.moved_steps[axis].checked_sub(then[axis])?;
            }
            frame.move_origin(steps)?;
            Some(Ahead {
                frame,
                tick: made.state.tick,
                moves: moving,
            })
        };
        let cells = rings.iter().filter_map(|(_, ring)| {
            let newest = &ring.newest()?.frame;
            (ring.before(u64::MAX)).find_map(|made| ahead(made, newest))
        });
        FramesAhead {
            rate,
            cells: cells.collect(),
            joints: joints.clone(),
        }
    }

    /// The frames of the cells at `tick`. A cell so far away that its origin
    /// does not fit is left out.
    pub fn at(&self, tick: u64) -> BTreeMap<CellId, CellFrame> {
        let there = |ahead: &Ahead| {
            let us = time_us(self.rate, tick) - time_us(self.rate, ahead.tick);
            let mut frame = ahead.frame;
            for (mm, speed) in frame.origin_mm.iter_mut().zip(ahead.moves.velocity) {
                let way = f64::from(speed) * us as f64 / 1000.0;
                *mm = mm.saturating_add(way.round() as i64);
            }
            // A tick before the snapshot turns it back.
            let spin = (ahead.moves.spin).map(|part| f64::from(part) * us.signum() as f64);
            frame.rot = frame.rot.turned(spin, us.unsigned_abs() as f64 / 1e6);
            Some((frame.id, frame.checked().ok()?))
        };
        self.cells.iter().filter_map(there).collect()
    }

    /// The way from the frame `from` to the frame `to` at `tick`.
    pub fn way(&self, from: Spot, to: Spot, tick: u64) -> Option<RigidXform> {
        if from.cell == to.cell {
            return Some(to.since(from.moved_steps));
        }
        if let Some(way) = self.joints.between(from, to) {
            return Some(way);
        }
        let frames = self.at(tick);
        let newest = |spot: Spot| Some(frames.get(&spot.cell?)?.since(spot.moved_steps));
        newest(from)?
            .then(frame_xform(&frames, from.cell?, to.cell?)?)?
            .then(newest(to)?.inverse())
    }

    /// How fast the place `at` of `cell`, in metres, moves through the universe at
    /// `tick` when it stands still in the cell. The answer is in metres per second
    /// along the axes of the cell.
    pub fn velocity(&self, tick: u64, cell: CellId, at: Vec3) -> Vec3 {
        let of = |frame: &CellFrame| {
            let mut cells = self.cells.iter();
            Some(cells.find(|ahead| ahead.frame.id == frame.id)?.moves)
        };
        moving_with(&self.at(tick), (cell, at), of).velocity
    }
}
