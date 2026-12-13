//! A body that leans with the floor (`appearance.2da`'s `groundtilt`: T3-M4,
//! the astromechs, the Mark Two and Four droids, banthas, dewbacks and
//! rontos): drawn turned from upright to the slope under its middle, eased
//! as the floor changes, and standing on that slope rather than on the
//! corner of the sim's box (which rests on the slope's high side, its
//! middle over air). View-side only: the sim's box and its movement down
//! the slope are untouched.

use bevy::math::{Quat, Vec3};
use collision::player::WALKABLE_NORMAL_Z;
use collision::{Contents, Extents};

const EASE_MS: f32 = rules::creatures::ground::EASE_MS;
const REACH_M: f32 = rules::creatures::ground::REACH_M;
const LEVEL_NORMAL_Z: f32 = rules::creatures::ground::LEVEL_NORMAL_Z;

/// The walkable floor under a body's middle: its height and its up.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Floor {
    /// Metres, game space.
    pub z: f32,
    pub normal: Vec3,
}

/// The walkable floor under a body whose box's middle is at `middle` and
/// whose soles are at `soles` (game space, metres), no further than
/// `REACH_M` below the soles, through `level` as the sim traces it with
/// `states` (`sim::Level::with`).
pub fn floor_under(
    level: &sim::Level,
    states: Option<&[u8]>,
    (middle, soles): (Vec3, Vec3),
) -> Option<Floor> {
    floor_down(level, states, middle, soles.z - REACH_M)
}

/// The walkable floor straight down from `from` (game space, metres) to the
/// height `bottom`, through `level` as the sim traces it with `states`: a
/// point's trace that starts outside the solid and meets a face walkable
/// by its slope (`WALKABLE_NORMAL_Z`). A foot's floor (`foot_plant`) is
/// found so too.
pub fn floor_down(
    level: &sim::Level,
    states: Option<&[u8]>,
    from: Vec3,
    bottom: f32,
) -> Option<Floor> {
    let trace = level.with_unremembered(states, |world| {
        world.trace(
            from.to_array(),
            from.with_z(bottom).to_array(),
            &Extents::POINT,
            Contents::SOLID,
        )
    });
    let normal = Vec3::from_array(trace.plane.normal);
    (!trace.start_solid && trace.fraction < 1.0 && normal.z >= WALKABLE_NORMAL_Z).then_some(Floor {
        z: trace.end[2],
        normal,
    })
}

/// How a leaning body stands: how far it leans (its `groundtilt`), its up
/// as last drawn and when (ms).
#[derive(Debug, Clone, Copy)]
pub struct Lean {
    share: f32,
    up: Option<(Vec3, f64)>,
}

impl Lean {
    /// A body leaning `share` of the way with the floor; none for one that
    /// stands upright.
    pub fn new(share: f32) -> Option<Lean> {
        (share > 0.0).then_some(Lean { share, up: None })
    }

    /// Where the body standing at `soles` is drawn at `ms` over `floor`
    /// (`floor_under`) and how it is turned from upright: its up eased
    /// toward the floor's (upright with no floor found), with a time
    /// constant of `EASE_MS`; on a sloping floor it stands on the slope
    /// under its middle. Time going back (a rewind) holds the lean.
    pub fn stand(&mut self, floor: Option<Floor>, soles: Vec3, ms: f64) -> (Vec3, Quat) {
        let wanted = floor.map_or(Vec3::Z, |floor| {
            Vec3::Z.lerp(floor.normal, self.share).normalize_or(Vec3::Z)
        });
        let up = match self.up {
            Some((up, at)) => {
                let elapsed = (ms - at).max(0.0) as f32;
                let eased = 1.0 - (-elapsed / EASE_MS).exp();
                up.lerp(wanted, eased).normalize_or(wanted)
            }
            None => wanted,
        };
        self.up = Some((up, ms));
        (on_slope(floor, soles), Quat::from_rotation_arc(Vec3::Z, up))
    }
}

/// Where a body whose box stands at `soles` is drawn over `floor`
/// (`floor_under`): on a sloping floor, on the slope under its middle, not
/// on the box's corner resting on the slope's high side (KOTOR's walker is
/// a point); on a level one, where its box is, so it does not sink off a
/// ledge.
pub fn on_slope(floor: Option<Floor>, soles: Vec3) -> Vec3 {
    match floor {
        Some(floor) if floor.normal.z < LEVEL_NORMAL_Z => soles.with_z(floor.z),
        _ => soles,
    }
}

/// True when the player's collision box at `(middle, soles)` is currently
/// supported by a walkable sloping face (rather than a horizontal ledge).
///
/// Used at flat-to-upslope transitions: up to `HALF_WIDTH` (~0.38 m) before
/// the body's center reaches a ramp, the leading edge of the sim AABB climbs
/// the ramp and lifts `soles.z` above the flat floor under the center. Tracing
/// the box down distinguishes that ramp contact (`normal.z < LEVEL_NORMAL_Z`)
/// from overhanging a horizontal ledge (`normal.z >= LEVEL_NORMAL_Z`), keeping
/// height continuous across the flat-to-ramp crease without sinking off ledges.
pub fn box_on_slope(level: &sim::Level, states: Option<&[u8]>, middle: Vec3, soles: Vec3) -> bool {
    let hw = collision::player::HALF_WIDTH * collision::UNIT;
    let sole_z = (soles.z - middle.z).min(-0.05);
    let ext = Extents {
        mins: [-hw, -hw, sole_z],
        maxs: [hw, hw, 0.2],
    };
    let start = middle + Vec3::Z * 0.02;
    let end = middle - Vec3::Z * 0.08;
    let trace = level.with_unremembered(states, |world| {
        world.trace(start.to_array(), end.to_array(), &ext, Contents::SOLID)
    });
    !trace.start_solid
        && trace.fraction < 1.0
        && trace.plane.normal[2] >= WALKABLE_NORMAL_Z
        && trace.plane.normal[2] < LEVEL_NORMAL_Z
}

/// Like [`on_slope`], plus handles the flat-to-upslope approach band where the
/// sim AABB's leading edge is already climbing a ramp while the body center is
/// still over the adjacent flat floor (`box_on_slope`).
pub fn on_slope_grounded(
    level: &sim::Level,
    states: Option<&[u8]>,
    (middle, soles): (Vec3, Vec3),
    floor: Option<Floor>,
) -> Vec3 {
    let Some(floor) = floor else {
        return soles;
    };
    if floor.normal.z < LEVEL_NORMAL_Z {
        return soles.with_z(floor.z);
    }
    let gap = soles.z - floor.z;
    if gap > 0.004 && gap <= 0.35 && box_on_slope(level, states, middle, soles) {
        return soles.with_z(floor.z);
    }
    soles
}
