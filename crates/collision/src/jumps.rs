//! Whether a character gets from one floor to another by a jump or a drop
//! (`link_lands`): up, across, then down. Both navigation mesh building
//! (`nav::NavMesh::add_links`) and kjk Studio validate links this way.
//!
//! Routed characters jump without mid-air crouch lift (decisions D6 and D22),
//! so a plain jump rises at most `PLAIN_JUMP_RISE` (1.27 m). Time in the air
//! is computed from the link's actual vertical rise, and horizontal reach is
//! parameterized by the character's running speed.

use crate::player::{
    BASE_SPEED, GRAVITY, HALF_WIDTH, SOLE_Z, STAND_HEIGHT, STEP_HEIGHT,
    WALKABLE_NORMAL_Z as WALK_NORMAL,
};
use crate::vector::DetFloat as _;
use crate::{CollisionWorld, Contents, Extents, UNIT};

/// JA's step height in metres (`18 * 0.0254 = 0.4572` m).
const STEP: f32 = STEP_HEIGHT * UNIT;

/// A plain jump's apex height in units, the one every character makes.
pub const PLAIN_JUMP: f32 = 32.0;

/// The highest vertical rise a plain jump can clear without crouch lift, in
/// metres (`(32 + 18) * 0.0254 = 1.27` m, matching `level_data::area::HIGHEST_JUMP`).
pub const PLAIN_JUMP_RISE: f32 = (PLAIN_JUMP + STEP_HEIGHT) * UNIT;

/// KOTOR's normal running speed in metres per second (decision D6).
pub const KOTOR_RUN_SPEED_MPS: f32 = 4.0;

/// Jedi Academy's unpaced base running speed in metres per second
/// (`250 * 0.0254 = 6.35` m/s).
pub const JA_RUN_SPEED_MPS: f32 = BASE_SPEED * UNIT;

/// How far (metres) under or over a link's end a jump or drop may land and
/// still count as landing at that point.
const LANDS_WITHIN: f32 = 0.5;

/// Default vertical clearance above the higher endpoint (metres) that a jump
/// arc clears when tracing for obstacles.
pub const DEFAULT_ARC_LIP_M: f32 = 0.30;

/// Maximum vertical rise (metres) a jump of `height` units can clear without
/// crouch lift: apex height plus `STEP_HEIGHT`.
pub fn max_jump_rise(height: f32) -> f32 {
    (height + STEP_HEIGHT) * UNIT
}

/// Time in the air (seconds) for a jump of `height` units (apex `height * UNIT`)
/// with vertical displacement `rise = to_z - from_z` (metres).
///
/// Returns `None` when `height` or `rise` is non-finite, `height <= 0.0`, or
/// `rise` exceeds `(height + STEP_HEIGHT) * UNIT`. For rises between the apex
/// height and `apex + STEP_HEIGHT`, the character catches the ledge at apex
/// via `STEP_HEIGHT`, so descent time is zero.
pub fn airtime(height: f32, rise: f32) -> Option<f32> {
    if !height.is_finite() || !rise.is_finite() || height <= 0.0 {
        return None;
    }
    let h = height * UNIT;
    let max_rise = max_jump_rise(height);
    if rise > max_rise {
        return None;
    }
    let g = GRAVITY * UNIT;
    let t_up = (2.0 * h / g).sqrt();
    let t_down = if rise <= h {
        (2.0 * (h - rise) / g).sqrt()
    } else {
        0.0
    };
    Some(t_up + t_down)
}

/// Maximum vertical rise (metres) and maximum flat-ground horizontal distance
/// (metres) for a jump of `height` units at `run_speed_mps` metres per second,
/// without crouch lift.
pub fn jump_reach(height: f32, run_speed_mps: f32) -> (f32, f32) {
    let rise = max_jump_rise(height);
    let flat = airtime(height, 0.0).unwrap_or(0.0) * run_speed_mps.fmax(0.0);
    (rise, flat)
}

/// Minimum running speed (metres per second) required to cross from `from` to
/// `to` by a jump of `height` units or a drop (`drop = true`).
///
/// Returns `Ok(0.0)` for valid drops (`rise <= STEP_HEIGHT * UNIT`),
/// `Ok(flat / airtime)` for valid jumps, or `Err` when coordinates are
/// non-finite, a drop goes up past step height, or a jump rises past
/// `(height + STEP_HEIGHT) * UNIT`.
pub fn min_run_speed_mps(
    from: [f32; 3],
    to: [f32; 3],
    height: f32,
    drop: bool,
) -> Result<f32, String> {
    if !from
        .iter()
        .chain(&to)
        .chain(&[height])
        .all(|v| v.is_finite())
    {
        return Err("Link has a non-finite coordinate.".into());
    }
    let rise = to[2] - from[2];
    if drop {
        if rise > STEP {
            return Err(format!(
                "Drop must go down (landing is {rise:.2} m higher than start)."
            ));
        }
        return Ok(0.0);
    }
    let ledge = max_jump_rise(height);
    let Some(time) = airtime(height, rise) else {
        return Err(format!(
            "Landing is {rise:.2} m higher (max jump height: {ledge:.2} m)."
        ));
    };
    let dx = to[0] - from[0];
    let dy = to[1] - from[1];
    let flat = (dx * dx + dy * dy).sqrt();
    Ok(flat / time)
}

/// The player's standing box (JA's, 30 × 30 × 64 units), metres.
pub fn player_box() -> Extents {
    Extents {
        mins: [-HALF_WIDTH * UNIT, -HALF_WIDTH * UNIT, SOLE_Z * UNIT],
        maxs: [HALF_WIDTH * UNIT, HALF_WIDTH * UNIT, STAND_HEIGHT * UNIT],
    }
}

/// Whether a character standing with its feet at `from` (metres) can reach
/// `to` by a jump `height` units high at `run_speed_mps`, or by stepping off
/// and falling (`drop`), using [`DEFAULT_ARC_LIP_M`] vertical clearance.
pub fn link_lands(
    world: &dyn CollisionWorld,
    (from, to): ([f32; 3], [f32; 3]),
    height: f32,
    run_speed_mps: f32,
    drop: bool,
) -> Result<(), String> {
    link_lands_with_lip(
        world,
        (from, to),
        height,
        run_speed_mps,
        drop,
        DEFAULT_ARC_LIP_M,
    )
}

/// Like [`link_lands`], with a caller-supplied `arc_lip_m` vertical clearance
/// above the higher endpoint for jump arcs.
pub fn link_lands_with_lip(
    world: &dyn CollisionWorld,
    (from, to): ([f32; 3], [f32; 3]),
    height: f32,
    run_speed_mps: f32,
    drop: bool,
    arc_lip_m: f32,
) -> Result<(), String> {
    if !run_speed_mps.is_finite() || run_speed_mps < 0.0 {
        return Err("Run speed must be finite and non-negative.".into());
    }
    if !arc_lip_m.is_finite() || arc_lip_m < 0.0 {
        return Err("Arc lip clearance must be finite and non-negative.".into());
    }
    let min_speed = min_run_speed_mps(from, to, height, drop)?;
    let dx = to[0] - from[0];
    let dy = to[1] - from[1];
    let flat = (dx * dx + dy * dy).sqrt();
    let rise = to[2] - from[2];
    if !drop {
        let time = airtime(height, rise).expect("validated by min_run_speed_mps");
        let max_distance = run_speed_mps * time;
        if min_speed > run_speed_mps || flat > max_distance {
            return Err(format!(
                "Landing is {flat:.2} m away (max jump distance at {run_speed_mps:.2} m/s: {max_distance:.2} m; needs {min_speed:.2} m/s)."
            ));
        }
    }
    let player = player_box();
    let mask = Contents::PLAYER_SOLID;
    let origin = |feet: [f32; 3]| [feet[0], feet[1], feet[2] - SOLE_Z * UNIT + 0.01];
    let trace = |start: [f32; 3], end: [f32; 3]| world.trace(start, end, &player, mask);
    let start = origin(from);
    let lift = if drop {
        STEP
    } else {
        rise.fmax(0.0) + arc_lip_m
    };
    let up = trace(start, [start[0], start[1], start[2] + lift]);
    if up.start_solid {
        return Err("Not enough clearance at start point.".into());
    }
    if up.fraction < 1.0 {
        return Err(format!(
            "Ceiling too low at start ({:.2} m overhead).",
            up.end[2] - start[2]
        ));
    }
    let over = [to[0], to[1], up.end[2]];
    let across = trace(up.end, over);
    if across.fraction < 1.0 {
        return Err(format!(
            "Path blocked by obstacle {:.2} m along jump.",
            across.fraction * flat
        ));
    }
    let landing = origin(to);
    let down = trace(over, [over[0], over[1], landing[2] - 2.0]);
    if down.fraction >= 1.0 {
        return Err("No solid surface within 2 m below landing point.".into());
    }
    if down.plane.normal[2] < WALK_NORMAL {
        return Err("Landing surface is too steep.".into());
    }
    let off = down.end[2] - landing[2];
    if off.abs() > LANDS_WITHIN {
        return Err(format!(
            "Actual landing is {:.2} m {} target point.",
            off.abs(),
            if off > 0.0 { "above" } else { "below" }
        ));
    }
    Ok(())
}
