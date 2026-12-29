//! Grounded KOTOR locomotion (`LocomotionMode::GroundNav`), deterministic
//! `ForceLeap` ballistic arcs, `ModNavGoals` steering helpers, and replicated
//! paired combat choreography exchanges (`CombatExchange`, PR 5.4).

use crate::math::DetFloat as _;
use std::collections::BTreeMap;

use bevy_ecs::prelude::*;
use collision::{CollisionWorld, Contents, Extents, Shape, UNIT};
use sim_core::hooks::{ModCombatExchangeEntry, SimCmdForceLeap};

use super::{Fighting, Object, Player, PlayerSheet, Static};
use crate::combat::Fighter;
use crate::combat::effects::{self, Modifies};
use crate::combat::idle::Acting;
use crate::combat::mind;
use crate::combat::rounds::{self, Table as RoundsTable};
use crate::input::{Command, buttons};
use crate::math::{self, Vec3};
use crate::motion::{self, Anim, Ground, MotionState, motion_flags};
use crate::script::effects::blows;
use crate::snapshot::SimId;
use crate::walk;

/// Fallback KOTOR `PLAYER` walk speed (m/s) when a level carries no
/// `creaturespeed.2da` table (box/arena proving grounds).
pub const DEFAULT_KOTOR_WALK_MPS: f32 = 1.75;

/// Fallback KOTOR `PLAYER` run speed (m/s) when a level carries no
/// `creaturespeed.2da` table (box/arena proving grounds).
pub const DEFAULT_KOTOR_RUN_MPS: f32 = 4.0;

/// Smooth yaw turn speed in `ground_nav` mode (degrees/s).
pub const GROUND_NAV_TURN_DEG_S: f32 = 540.0;

/// Minimum horizontal step considered actual motion (units).
pub(super) const GROUND_NAV_MOVE_EPS: f32 = 1e-4;

/// Maximum `ForceLeap` reach (metres).
const FORCE_LEAP_MAX_RANGE_M: f32 = 30.0;

/// Minimum `ForceLeap` reach (metres).
const FORCE_LEAP_MIN_RANGE_M: f32 = 0.5;

/// Horizontal speed of a deterministic `ForceLeap` ballistic arc (m/s),
/// tuned to match authentic KOTOR 1 PC ~0.65 s Force Jump cadence across 12-15 m.
const FORCE_LEAP_SPEED_MPS: f32 = 18.0;

/// Bounds on `ForceLeap` ballistic arc duration (ms).
const FORCE_LEAP_MIN_MS: u32 = 240;
const FORCE_LEAP_MAX_MS: u32 = 700;

/// Ballistic arc apex height as a share of horizontal distance, clamped to
/// `[FORCE_LEAP_MIN_APEX_M, FORCE_LEAP_MAX_APEX_M]`.
const FORCE_LEAP_APEX_RATIO: f32 = 0.20;
const FORCE_LEAP_MIN_APEX_M: f32 = 1.0;
const FORCE_LEAP_MAX_APEX_M: f32 = 2.4;

/// Preferred melee landing standoff distance from target centre (m).
const FORCE_LEAP_STANDOFF_M: f32 = 1.4;

/// Duration (ms) and hit moment (ms) of the replicated `ForceLeap` landing
/// choreography exchange.
const FORCE_LEAP_EXCHANGE_MS: u16 = 1_500;
const FORCE_LEAP_HIT_MS: u16 = 100;

pub use sim_world::ground_nav::{
    ActiveCombatExchanges, CombatExchange, CombatExchangeKind, EXCHANGE_FLAG_CLOSE_THROW,
    EXCHANGE_FLAG_DEFLECTED, FacingGoalEntry, MAX_MOD_FACING_GOALS, MAX_MOD_NAV_GOALS,
    MAX_REPLICATED_EXCHANGES, NavGoalEntry, WeaponGripStyle, classify_exchange_kind,
    creature_model, opt_sim_id, walks_or_runs_motion,
};

/// Hard cap on active `ForceLeap` arcs stored in snapshots.
pub const MAX_FORCE_LEAPS: usize = 64;

/// Bit flag on [`CombatExchange::flags`] marking a reflected blaster bolt.
pub const EXCHANGE_FLAG_REFLECTED: u16 = 1 << 4;

/// Active deterministic `ForceLeap` ballistic arc tracked by the authority.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ForceLeapArc {
    pub actor: SimId,
    pub target: SimId,
    pub start_origin: Vec3,
    pub land_origin: Vec3,
    pub start_ms: u64,
    pub duration_ms: u32,
    pub apex_units: f32,
    pub yaw_deg: f32,
    pub defender_grip: WeaponGripStyle,
    pub mod_index: u16,
}

impl ForceLeapArc {
    pub(crate) fn encode(&self, out: &mut crate::wire::Writer) {
        out.u32(self.actor.0);
        out.u32(self.target.0);
        for value in self.start_origin.into_iter().chain(self.land_origin) {
            out.f32(value);
        }
        out.u64(self.start_ms);
        out.u32(self.duration_ms);
        out.f32(self.apex_units);
        out.f32(self.yaw_deg);
        out.u8(self.defender_grip as u8);
        out.u16(self.mod_index);
    }

    pub(crate) fn decode(
        input: &mut crate::wire::Reader,
    ) -> Result<Self, crate::wire::DecodeError> {
        let actor = SimId(input.u32()?);
        let target = SimId(input.u32()?);
        let start_origin = [input.f32()?, input.f32()?, input.f32()?];
        let land_origin = [input.f32()?, input.f32()?, input.f32()?];
        let start_ms = input.u64()?;
        let duration_ms = input.u32()?;
        let apex_units = input.f32()?;
        let yaw_deg = input.f32()?;
        let grip_at = input.at();
        let defender_grip = WeaponGripStyle::from_u8(input.u8()?)
            .ok_or_else(|| input.invalid("force leap defender grip", grip_at))?;
        let mod_index = input.u16()?;
        Ok(Self {
            actor,
            target,
            start_origin,
            land_origin,
            start_ms,
            duration_ms,
            apex_units,
            yaw_deg,
            defender_grip,
            mod_index,
        })
    }

    pub(crate) fn encode_list(list: &[Self], out: &mut crate::wire::Writer) {
        let count = list.len().min(MAX_FORCE_LEAPS);
        out.u16(count as u16);
        for arc in &list[..count] {
            arc.encode(out);
        }
    }

    pub(crate) fn decode_list(
        input: &mut crate::wire::Reader,
    ) -> Result<Vec<Self>, crate::wire::DecodeError> {
        let at = input.at();
        let count = usize::from(input.u16()?);
        if count > MAX_FORCE_LEAPS {
            return Err(input.invalid("force leaps count", at));
        }
        (0..count).map(|_| Self::decode(input)).collect()
    }
}

/// Active `ForceLeap` arcs keyed by actor `SimId.0`.
#[derive(Resource, Debug, Clone, Default)]
pub struct ActiveForceLeaps(pub BTreeMap<u32, ForceLeapArc>);

impl ActiveForceLeaps {
    pub fn from_snapshot(arcs: &[ForceLeapArc]) -> Self {
        Self(arcs.iter().map(|arc| (arc.actor.0, *arc)).collect())
    }

    pub fn to_snapshot(&self) -> Vec<ForceLeapArc> {
        self.0.values().copied().collect()
    }
}

/// Active off-mesh navigation link crossings by actor `SimId.0`, mirrored into
/// [`crate::snapshot::Snapshot::link_crossings`].
#[derive(Resource, Debug, Clone, Default)]
pub(crate) struct ActiveLinkCrossings(pub BTreeMap<u32, walk::LinkCrossing>);

impl ActiveLinkCrossings {
    pub fn from_snapshot(list: &[(SimId, walk::LinkCrossing)]) -> Self {
        Self(
            list.iter()
                .map(|(id, crossing)| (id.0, *crossing))
                .collect(),
        )
    }

    /// Crossings in ascending actor id order for snapshot persistence.
    pub fn to_snapshot(&self) -> Vec<(SimId, walk::LinkCrossing)> {
        self.0.iter().map(|(&id, &c)| (SimId(id), c)).collect()
    }
}

/// Shortest-arc wrap of `deg` into `(-180.0, 180.0]`.
pub fn wrap_deg(deg: f32) -> f32 {
    let mut d = deg % 360.0;
    if d > 180.0 {
        d -= 360.0;
    } else if d <= -180.0 {
        d += 360.0;
    }
    d
}

/// Smoothly turns `current_deg` toward `target_deg` over `dt_s` at
/// [`GROUND_NAV_TURN_DEG_S`].
pub fn turn_yaw_toward(current_deg: f32, target_deg: f32, dt_s: f32) -> f32 {
    let delta = wrap_deg(target_deg - current_deg);
    let max_step = GROUND_NAV_TURN_DEG_S * dt_s.fmax(0.0);
    wrap_deg(current_deg + delta.clamp(-max_step, max_step))
}

/// Turns a body one step of `msec` toward `yaw_deg` at
/// [`GROUND_NAV_TURN_DEG_S`] (`SimCmd::SetNavGoal` with `FACE_TARGET`, once
/// the body reached its goal). A player's body (`keeps_heading`) turns apart
/// from its camera's heading: its view offset stays, so the heading its
/// player looks along (`Command::angles` with the offset added) does not
/// move. Any other body turns as [`MotionState::face`] turns it. Returns
/// whether the body now faces `yaw_deg`.
pub fn turn_body_toward(
    ps: &mut MotionState,
    yaw_deg: f32,
    msec: u32,
    keeps_heading: bool,
) -> bool {
    let yaw = turn_yaw_toward(ps.view[1], yaw_deg, msec as f32 / 1000.0);
    if keeps_heading {
        ps.view[1] = yaw;
    } else {
        ps.face(yaw);
    }
    wrap_deg(yaw_deg - ps.view[1]).abs() < 0.5
}

/// Computes the authentic KOTOR movement speed multiplier for `ground_nav`,
/// respecting Force Speed / Knight Speed / Master Speed, Fury / Rage,
/// Slow / Affliction / Plague, and `Modifies::Speed` lasting effects.
pub fn kotor_speed_multiplier(
    fighter: &Fighter,
    ps: &MotionState,
    now: u64,
    book: &rules::RuleBook,
) -> f32 {
    let ja = ps.run_speed / book.movement.ground.base_speed.fmax(1.0);
    let mut mult = effects::kotor_multiplier_with_rules(fighter, ja, now, book);

    // If `force.speed_until > now` without a scripted `Modifies::Speed` effect
    // (e.g. direct/arena Force Speed or mod-applied speed state), apply KOTOR's
    // speed ceiling (`most_multiplier`, 1.5x).
    if fighter.force.speed_until > now
        && !fighter
            .effects
            .scripted(crate::combat::force::Power::Speed, now)
    {
        let speed_boost = book.walking.pace.most_multiplier;
        mult = mult.fmax(speed_boost);
    }

    // Respect TSL `Modifies::Fury` movement speed boost even when applied
    // standalone without a paired `Modifies::Speed` effect.
    if fighter.effects.has(Modifies::Fury, now)
        && fighter.effects.speed_factor_with_rules(now, true, book) <= 1.0
    {
        mult *= book.force.rage.speed;
    }

    mult.clamp(
        book.walking.pace.least_multiplier,
        book.walking.pace.most_multiplier,
    )
}

/// Target KOTOR ground speed (m/s) for an actor in `LocomotionMode::GroundNav`.
pub fn target_speed_mps(
    rates: Option<(f32, f32)>,
    fighter: &Fighter,
    ps: &MotionState,
    running: bool,
    now: u64,
    book: &rules::RuleBook,
) -> f32 {
    let rates = rates.unwrap_or((DEFAULT_KOTOR_WALK_MPS, DEFAULT_KOTOR_RUN_MPS));
    let mult = kotor_speed_multiplier(fighter, ps, now, book);
    walk::kotor_speed_with_rules(rates, mult, running, book)
}

/// Computes an actor's navigation link capabilities and effective speed (m/s)
/// from its movement rates, droid legless flag, walk-only/stealth-walk state,
/// wandering state, active locomotion mode, and live rule book.
#[allow(clippy::too_many_arguments)]
pub(crate) fn actor_link_caps(
    rates: Option<(f32, f32)>,
    fighter: &Fighter,
    ps: &MotionState,
    legless: bool,
    walk_only: bool,
    stealth_walk: bool,
    wandering: bool,
    ground_nav: bool,
    now: u64,
    book: &rules::RuleBook,
) -> (collision::nav::LinkCaps, f32) {
    if wandering {
        return (collision::nav::LinkCaps::NONE, 0.0);
    }
    if let Some((walk, run)) = rates
        && walk <= 0.0
        && run <= 0.0
    {
        return (collision::nav::LinkCaps::NONE, 0.0);
    }
    let mult = kotor_speed_multiplier(fighter, ps, now, book);
    let run_mps = match rates {
        Some(r) => walk::kotor_speed_with_rules(r, mult, true, book),
        None if ground_nav => walk::kotor_speed_with_rules(
            (DEFAULT_KOTOR_WALK_MPS, DEFAULT_KOTOR_RUN_MPS),
            mult,
            true,
            book,
        ),
        None => (ps.run_speed * UNIT).fmax(book.walking.pace.least_run),
    };
    if legless || walk_only || stealth_walk {
        let walk_mps = match rates {
            Some(r) => walk::kotor_speed_with_rules(r, mult, false, book),
            None if ground_nav => walk::kotor_speed_with_rules(
                (DEFAULT_KOTOR_WALK_MPS, DEFAULT_KOTOR_RUN_MPS),
                mult,
                false,
                book,
            ),
            None => (run_mps * 0.5).fmax(book.walking.pace.least_walk),
        };
        return (collision::nav::LinkCaps::DROPS_ONLY, walk_mps.fmax(1.0));
    }
    (collision::nav::LinkCaps::with_run_speed(run_mps), run_mps)
}

/// Whether `seat` sent manual directional input (`WASD` / stick) this tick.
pub(super) fn seat_has_manual_movement(inputs: &super::Inputs, seat: crate::Seat) -> bool {
    inputs
        .0
        .get(seat)
        .is_some_and(|cmd| cmd.forward != 0 || cmd.right != 0)
}

/// Checks if the controlling seat sent manual directional input (`WASD` / stick)
/// and immediately cancels any active `ModNavGoal` for `actor_id`.
pub(super) fn cancel_nav_goal_on_manual_input(
    actor_id: SimId,
    avatar: Option<&super::Avatar>,
    lent: Option<SimId>,
    inputs: &super::Inputs,
    mod_nav_goals: &mut super::sim_v7::ModNavGoals,
    mind: &mut crate::combat::ai::Mind,
) -> bool {
    let seat = super::keyed_by(avatar.map(|a| a.0), actor_id, lent);
    let manual = seat.is_some_and(|s| seat_has_manual_movement(inputs, s));
    if manual && mod_nav_goals.0.remove(&actor_id.0).is_some() {
        mind.walker = None;
        return true;
    }
    false
}

/// Projects `origin` (units) onto the walkable floor height at `(origin[0], origin[1])`
/// using the level's `NavMesh` when present, else a downward upright trace.
///
/// The `NavMesh` is read with the walkmesh profile, so a steep face counts
/// as floor. K1 marks a walkmesh face walkable by its surface material's
/// `Walk` column in `surfacemat.2da`, and it makes no test of the face's
/// slope when it loads a room's walkmesh. The Classic
/// walk planner (`LocomotionMode::walk_profile`) also crosses steep faces.
/// With the action mode's profile, the step refused every steep face. On
/// the Ebon Hawk's outer hull in TSL's prologue (`002ebo`), the player's
/// keyed walk to the exposed wires met a steep face 0.4 m north of a corner
/// of its route. The player then slid east along the face's edge and never
/// reached the wires.
pub(super) fn floor_z_at(
    level: &super::Level,
    world: &dyn CollisionWorld,
    origin: Vec3,
    maxs_z: f32,
    book: &rules::RuleBook,
) -> Option<f32> {
    let step_up = motion::STEP_HEIGHT * UNIT;
    let step_down = (motion::STEP_HEIGHT * 2.0) * UNIT;
    if let Some(nav) = level.nav() {
        let soles_m = [
            origin[0] * UNIT,
            origin[1] * UNIT,
            (origin[2] + motion::SOLE_Z) * UNIT,
        ];
        let walkmesh = collision::nav::NavProfile::Walkmesh;
        if let Some(h_m) = nav.height_profile(soles_m, step_down, step_up, walkmesh) {
            return Some(h_m / UNIT + book.walking.walker.lift - motion::SOLE_Z);
        }
        return None;
    }
    solid_floor_z_at(world, origin, maxs_z, book)
}

/// Projects `origin` (units) onto the walkable collision geometry beneath it,
/// independent of the level's `NavMesh`. Used on levels without a walkmesh and
/// when an actor starts off the walkmesh (e.g. switched into `ground_nav` on a
/// raised crate or ledge) so it can walk across solid surfaces back to the mesh.
fn solid_floor_z_at(
    world: &dyn CollisionWorld,
    origin: Vec3,
    maxs_z: f32,
    book: &rules::RuleBook,
) -> Option<f32> {
    let step_up = motion::STEP_HEIGHT * UNIT;
    let step_down = (motion::STEP_HEIGHT * 2.0) * UNIT;
    let half = book.movement.body.half_width * UNIT;
    let shape = Shape::Upright(Extents {
        mins: [-half, -half, book.movement.body.sole_z * UNIT],
        maxs: [half, half, maxs_z * UNIT],
    });
    let start_m = [
        origin[0] * UNIT,
        origin[1] * UNIT,
        origin[2] * UNIT + step_up,
    ];
    let end_m = [
        origin[0] * UNIT,
        origin[1] * UNIT,
        origin[2] * UNIT - step_down,
    ];
    let trace = world.sweep(start_m, end_m, &shape, Contents::PLAYER_SOLID);
    if !trace.start_solid
        && trace.fraction < 1.0
        && trace.plane.normal[2] >= motion::WALKABLE_NORMAL_Z
    {
        Some(trace.end[2] / UNIT)
    } else if trace.start_solid {
        Some(origin[2])
    } else {
        None
    }
}

/// Whether `cand` (units) is strictly nearer in XY to the nearest walkmesh
/// face than `origin` (units). Used to let an actor stranded off the walkmesh
/// step back toward it without letting an on-mesh actor ever step off.
fn closer_to_walkmesh(
    level: &super::Level,
    origin: Vec3,
    cand: Vec3,
    book: &rules::RuleBook,
) -> bool {
    let Some(nav) = level.nav() else {
        return false;
    };
    let back_on_m = book.walking.searches.back_on_m;
    let soles = [
        origin[0] * UNIT,
        origin[1] * UNIT,
        (origin[2] + motion::SOLE_Z) * UNIT,
    ];
    let Some([tx, ty, _]) = nav.nearest_profile(
        soles,
        back_on_m,
        back_on_m,
        back_on_m,
        collision::nav::NavProfile::Walkmesh,
    ) else {
        return false;
    };
    let ox = origin[0] * UNIT - tx;
    let oy = origin[1] * UNIT - ty;
    let cx = cand[0] * UNIT - tx;
    let cy = cand[1] * UNIT - ty;
    cx * cx + cy * cy + GROUND_NAV_MOVE_EPS < ox * ox + oy * oy
}

/// The island (`Walkmesh` profile) of the navigation mesh face under the
/// character standing at `origin` (units), or `None` when no face is under
/// it.
fn island_under(level: &super::Level, origin: Vec3, book: &rules::RuleBook) -> Option<u32> {
    let nav = level.nav()?;
    let soles_m = [
        origin[0] * UNIT,
        origin[1] * UNIT,
        (origin[2] + motion::SOLE_Z) * UNIT,
    ];
    let face = nav.locate_profile(
        soles_m,
        book.walking.searches.floor_below_m,
        book.walking.searches.floor_above_m,
        collision::nav::NavProfile::Walkmesh,
    )?;
    nav.faces.get(face as usize).map(|face| face.island)
}

/// How high over a standing body's origin (units) its waist is, for
/// `waist_passes`.
const WAIST_Z: f32 = 16.0;

/// Whether a body whose box the level already holds may move as a point
/// from the origin `from` to the origin `to` (units). A thin ray at the
/// body's waist must go from one to the other unstopped by a wall or a
/// closed door, and must leave the waist outside every solid.
///
/// The second test matters because a ray that ends just inside a wall does
/// not count the wall as met. The next step's ray would then start inside
/// it, and every step after that would be refused. The same ray traced back
/// from the new waist starts inside what the new waist stands in. In the
/// Ebon Hawk's port corridor (`005ebo`), which is narrower than the body's
/// box, the player was slid along Atton's side until the waist stood inside
/// the wall of a console, and the player could never move again.
pub(crate) fn waist_passes(world: &dyn CollisionWorld, from: Vec3, to: Vec3) -> bool {
    let waist = |at: Vec3| [at[0] * UNIT, at[1] * UNIT, (at[2] + WAIST_Z) * UNIT];
    let point = Shape::Box(Extents {
        mins: [0.0; 3],
        maxs: [0.0; 3],
    });
    let ray = world.sweep(waist(from), waist(to), &point, Contents::PLAYER_SOLID);
    let back = world.sweep(waist(to), waist(from), &point, Contents::PLAYER_SOLID);
    !ray.start_solid && ray.fraction >= 0.99 && !back.start_solid
}

/// Attempts a horizontal step `[dx, dy]` (units) from `origin` with step-up,
/// collision sweep, and walkmesh clamping. Returns `(new_origin, hit_normal)` if
/// the step succeeds (possibly shortened by collision).
pub(super) fn try_ground_step(
    level: &super::Level,
    world: &dyn CollisionWorld,
    origin: Vec3,
    dx: f32,
    dy: f32,
    maxs_z: f32,
    book: &rules::RuleBook,
) -> (Vec3, Option<Vec3>) {
    let half = book.movement.body.half_width * UNIT;
    let shape = Shape::Upright(Extents {
        mins: [-half, -half, book.movement.body.sole_z * UNIT],
        maxs: [half, half, maxs_z * UNIT],
    });
    let lift_m = motion::STEP_HEIGHT * UNIT;
    let from_m = [origin[0] * UNIT, origin[1] * UNIT, origin[2] * UNIT + 0.02];
    let to_m = [
        (origin[0] + dx) * UNIT,
        (origin[1] + dy) * UNIT,
        origin[2] * UNIT + 0.02,
    ];

    let mut trace = world.sweep(from_m, to_m, &shape, Contents::PLAYER_SOLID);
    // If flush against a solid wall plane (floating-point roundtrip), nudge
    // slightly toward the step direction so walking away from a wall succeeds.
    if trace.start_solid {
        let step_len = (dx * dx + dy * dy).sqrt();
        if step_len > GROUND_NAV_MOVE_EPS {
            let nx = dx / step_len;
            let ny = dy / step_len;
            let nudged = [from_m[0] + nx * 0.005, from_m[1] + ny * 0.005, from_m[2]];
            let retry = world.sweep(nudged, to_m, &shape, Contents::PLAYER_SOLID);
            if !retry.start_solid {
                trace = retry;
            }
        }
    }
    // If still start_solid on a level with a NavMesh (e.g. a combat route
    // stepped near a wall or prop edge), allow stepping out onto a valid
    // NavMesh tile provided a thin waist-height ray is not blocked by a wall
    // or closed door. The tile must belong to the island of the mesh the
    // character stands on. KOTOR's walkmesh never lets a character cross to
    // a face that no edge joins to its own. Without this check, a character
    // pressed flush against a wall in Anchorhead (tat_m17aa) stepped through
    // it onto a lone triangle of floor inside a rock, and could not get out.
    if trace.start_solid && level.nav().is_some() {
        let cand_full = [origin[0] + dx, origin[1] + dy, origin[2]];
        let same_island = island_under(level, origin, book)
            .is_none_or(|here| island_under(level, cand_full, book) == Some(here));
        if same_island && let Some(z) = floor_z_at(level, world, cand_full, maxs_z, book) {
            let to = [cand_full[0], cand_full[1], z];
            if waist_passes(world, origin, to) {
                return (to, None);
            }
        }
        if floor_z_at(level, world, origin, maxs_z, book).is_none()
            && closer_to_walkmesh(level, origin, cand_full, book)
        {
            let z = solid_floor_z_at(world, cand_full, maxs_z, book).unwrap_or(origin[2]);
            let to = [cand_full[0], cand_full[1], z];
            if waist_passes(world, origin, to) {
                return (to, None);
            }
        }
    }
    let mut hit_normal = (trace.fraction < 1.0).then_some(trace.plane.normal);

    // Try stepping up over stairs/curbs if blocked horizontally.
    if trace.fraction < 1.0 && !trace.start_solid {
        let up_from = [
            origin[0] * UNIT,
            origin[1] * UNIT,
            origin[2] * UNIT + lift_m,
        ];
        let up_to = [
            (origin[0] + dx) * UNIT,
            (origin[1] + dy) * UNIT,
            origin[2] * UNIT + lift_m,
        ];
        let up_trace = world.sweep(up_from, up_to, &shape, Contents::PLAYER_SOLID);
        if !up_trace.start_solid && up_trace.fraction > trace.fraction {
            trace = up_trace;
            hit_normal = (trace.fraction < 1.0).then_some(trace.plane.normal);
        }
    }

    // Keep a small clearance off blocked wall planes so `f32` unit/meter
    // roundtrips never embed into the plane on the next tick.
    let mut end_x_m = trace.end[0];
    let mut end_y_m = trace.end[1];
    if trace.fraction < 1.0 && !trace.start_solid {
        let n = trace.plane.normal;
        let n_xy = (n[0] * n[0] + n[1] * n[1]).sqrt();
        if n_xy > 0.01 {
            end_x_m += (n[0] / n_xy) * 0.002;
            end_y_m += (n[1] / n_xy) * 0.002;
        }
    }
    let cand_x = end_x_m / UNIT;
    let cand_y = end_y_m / UNIT;
    let cand = [cand_x, cand_y, origin[2]];

    if let Some(z) = floor_z_at(level, world, cand, maxs_z, book) {
        ([cand_x, cand_y, z], hit_normal)
    } else if floor_z_at(level, world, origin, maxs_z, book).is_none() {
        // Already off the walkmesh (e.g. switched into `ground_nav` on a
        // raised crate/ledge or pushed off the mesh during combat): let the
        // actor walk across solid geometry or step back toward the walkmesh
        // instead of clamping it frozen in place.
        if let Some(z) = solid_floor_z_at(world, cand, maxs_z, book) {
            ([cand_x, cand_y, z], hit_normal)
        } else if closer_to_walkmesh(level, origin, cand, book) {
            ([cand_x, cand_y, origin[2]], hit_normal)
        } else {
            (origin, hit_normal.or(Some([0.0, 0.0, 1.0])))
        }
    } else {
        // Target left the walkmesh or walkable floor — clamp back to origin.
        (origin, hit_normal.or(Some([0.0, 0.0, 1.0])))
    }
}

/// Whether a body at `origin` (units), sliding along a wall by the step
/// `[sdx, sdy]`, is stopped before it goes a quarter of its width further
/// on. The test looks half the body's width ahead. The edge of KOTOR's
/// walkmesh or another wall stops the body there.
///
/// Such a slide leads nowhere. In the Sith base on Taris (`tar_m09aa`), a
/// post stands at the corner where a side passage leaves the main corridor.
/// The walkmesh's edge lies 0.3 m north of the post's top. A body that made
/// for the passage was held by the post's east face. Each step it slid south
/// along the post to the walkmesh's edge. The next step it went round the
/// post's top, 0.04 m to the north. The step after that it slid south again,
/// and it swung so in place for good. KOTOR moves a character as a point on
/// its walkmesh, so the post never holds a character there.
fn slide_ends_near(
    level: &super::Level,
    world: &dyn CollisionWorld,
    origin: Vec3,
    [sdx, sdy]: [f32; 2],
    maxs_z: f32,
    book: &rules::RuleBook,
) -> bool {
    let length = (sdx * sdx + sdy * sdy).sqrt();
    if length <= GROUND_NAV_MOVE_EPS {
        return false;
    }
    let half = book.movement.body.half_width;
    let scale = half / length;
    let (end, _) = try_ground_step(level, world, origin, sdx * scale, sdy * scale, maxs_z, book);
    let gx = end[0] - origin[0];
    let gy = end[1] - origin[1];
    let gone = gx * gx + gy * gy;
    let half_step = half * 0.5;
    gone < half_step * half_step
}

/// How many spots along the wall, to each side, `round_wall_end` looks at.
const WALL_END_PROBES: u16 = 4;

/// Where a body at `origin` (units) moves this step when a wall with the
/// flat `normal` holds it from its step `[dx, dy]`, if the end of that wall
/// lies within the body's half width to one side. The body then moves along
/// the wall toward that end, as far as its step goes, so that the next steps
/// carry it round the end.
///
/// KOTOR moves a character as a point on its walkmesh, and the walkmesh's
/// edges already keep the character clear of the walls. The ground
/// navigation here moves the JA body box against the level's walls, so the
/// box can catch on the end of a wall where the walkmesh has floor beyond,
/// such as the edge of a doorway. A plain slide along the wall then carries
/// the body only as far as its step leans that way. On Nar Shaddaa's
/// landing pad (`301nar`) a walk west into a gap leaned 1% to the north,
/// so the body crept north along the wall and never reached the gap.
///
/// The ends are looked for at `WALL_END_PROBES` spots along the wall on
/// each side. The nearer end wins. Where both lie as near, the side the step
/// leans toward wins, then the side to the left of the wall's normal.
///
/// Only a body moved by its player's keys goes round. A body walked by its
/// mind follows the corners of its route, and its walker deals with a wall it
/// meets. Rounded as well, such a body was turned to one side of the wall's
/// end, then steered back by its walker, then turned again, and it swung in
/// place for good. The Czerka salvager in Telos's old military base (`232tel`)
/// swung so on his way out and never reached the base's entrance.
fn round_wall_end(
    level: &super::Level,
    world: &dyn CollisionWorld,
    origin: Vec3,
    [dx, dy]: [f32; 2],
    normal: Vec3,
    maxs_z: f32,
    book: &rules::RuleBook,
) -> Option<Vec3> {
    let length = |x: f32, y: f32| (x * x + y * y).sqrt();
    let flat = length(normal[0], normal[1]);
    let step = length(dx, dy);
    if flat <= 0.01 || step <= GROUND_NAV_MOVE_EPS {
        return None;
    }
    let (nx, ny) = (normal[0] / flat, normal[1] / flat);
    let moved = |from: Vec3, to: Vec3| length(to[0] - from[0], to[1] - from[1]);
    let reach = book.movement.body.half_width;
    let left = [-ny, nx];
    let lean = dx * left[0] + dy * left[1];
    let sides = if lean < 0.0 {
        [[ny, -nx], left]
    } else {
        [left, [ny, -nx]]
    };
    // The nearest probe (1 to `WALL_END_PROBES`) on `side` past which the
    // step is clear, if any.
    let end_on = |side: [f32; 2]| {
        (1..=WALL_END_PROBES).find(|&probe| {
            let along = reach * f32::from(probe) / f32::from(WALL_END_PROBES);
            let (at, _) = try_ground_step(
                level,
                world,
                origin,
                side[0] * along,
                side[1] * along,
                maxs_z,
                book,
            );
            if moved(origin, at) < along * 0.9 {
                return false;
            }
            let (past, _) = try_ground_step(level, world, at, dx, dy, maxs_z, book);
            moved(at, past) >= step * 0.5
        })
    };
    let (side, _) = sides
        .iter()
        .filter_map(|&side| end_on(side).map(|probe| (side, probe)))
        .min_by_key(|&(_, probe)| probe)?;
    let (around, _) = try_ground_step(
        level,
        world,
        origin,
        side[0] * step,
        side[1] * step,
        maxs_z,
        book,
    );
    (moved(origin, around) > GROUND_NAV_MOVE_EPS).then_some(around)
}

/// How far (units, x and y) a body's keys ask it to go in `dt_s` seconds at
/// KOTOR's speeds, and the way they point as a yaw. None without a key held.
fn keyed_step(
    ps: &MotionState,
    fighter: &Fighter,
    command: &Command,
    rates: Option<(f32, f32)>,
    (dt_s, now): (f32, u64),
    book: &rules::RuleBook,
) -> Option<([f32; 2], f32)> {
    let running = command.buttons & buttons::WALKING == 0;
    let forward = f32::from(command.forward) / 127.0;
    let right = f32::from(command.right) / 127.0;
    if (forward * forward + right * right).sqrt() < GROUND_NAV_MOVE_EPS || dt_s <= 0.0 {
        return None;
    }
    let cam_yaw = motion::view_of_with_rules(command.angles, ps.view_offset, book)[1];
    // Direction in world XY from camera heading + WASD axes (`forward` along
    // facing, `right` 90° clockwise in right-handed Z-up).
    let (sin_c, cos_c) = math::sin_cos_deg(cam_yaw);
    let mut dir_x = cos_c * forward + sin_c * right;
    let mut dir_y = sin_c * forward - cos_c * right;
    let dir_len = (dir_x * dir_x + dir_y * dir_y).sqrt();
    if dir_len > GROUND_NAV_MOVE_EPS {
        dir_x /= dir_len;
        dir_y /= dir_len;
    }

    let speed_mps = target_speed_mps(rates, fighter, ps, running, now, book);
    let max_axis = command
        .forward
        .unsigned_abs()
        .max(command.right.unsigned_abs()) as f32;
    let axis_denom = if running {
        127.0
    } else {
        f32::from(book.stealth.mode.walk_axis.max(1))
    };
    let stick_scale = (max_axis / axis_denom).clamp(0.0, 1.0);
    let speed_units = (speed_mps * stick_scale) / UNIT;
    let step = [dir_x * speed_units * dt_s, dir_y * speed_units * dt_s];
    Some((step, math::atan2_deg(dir_y, dir_x)))
}

/// One step of a body that is stuck where it stands (`motion::stuck`) while
/// KOTOR's walker has room and a floor there (`movement::tucked`). It walks
/// on the walkmesh alone, as KOTOR's own walker does, so it gets out of
/// whatever drawn geometry it is stuck in. The faces under a shut door and
/// those under a placeable stay closed to it.
///
/// KOTOR stands a party on the walkmesh and lets it walk wherever that
/// goes. This rule makes sure of the same here, whatever is drawn round the
/// place, also for a save made by a player who was stuck.
#[allow(clippy::too_many_arguments)]
pub(super) fn step_stuck_actor(
    level: &super::Level,
    ps: &MotionState,
    fighter: &Fighter,
    command: &Command,
    rates: Option<(f32, f32)>,
    (msec, now): (u32, u64),
    ways: &dyn walk::Ways,
    book: &rules::RuleBook,
) -> walk::Stepped {
    let dt_s = msec as f32 / 1000.0;
    let mut stepped = walk::Stepped {
        origin: ps.origin,
        velocity: [0.0; 3],
        yaw: ps.view[1],
        legs: Anim::BOTH_STAND1,
        bumped: None,
        door: None,
        pushed: None,
        slid: false,
        pass_through: false,
    };
    let Some(([dx, dy], way)) = keyed_step(ps, fighter, command, rates, (dt_s, now), book) else {
        return stepped;
    };
    stepped.yaw = turn_yaw_toward(ps.view[1], way, dt_s);
    let at = ps.origin;
    if let Some((next, slid)) = walk::along_walkmesh(
        level,
        at,
        [at[0] + dx, at[1] + dy, at[2]],
        &|index| {
            let state = ways.door(index);
            state.state != 0 && walk::passable(level, index, state)
        },
        &|face| ways.walls(face),
        book,
    ) {
        stepped.origin = next;
        stepped.velocity = math::scale(math::sub(next, at), 1.0 / dt_s);
        stepped.slid = slid;
        stepped.legs = if command.buttons & buttons::WALKING == 0 {
            Anim::BOTH_RUN1
        } else {
            Anim::BOTH_WALK1
        };
    }
    stepped
}

/// Executes one grounded KOTOR locomotion step (`LocomotionMode::GroundNav`)
/// for an actor not currently in a `ForceLeap` arc.
///
/// Produces a [`walk::Stepped`] fed directly into `motion::carry_with_rules`:
/// - Authentic KOTOR walk/run speeds (respecting Force Speed, Fury, Slow,
///   walk-toggle, and stealth walk penalties).
/// - Smooth yaw turning toward the movement direction. An idle actor keeps
///   the way it faces.
/// - Walkmesh-clamped horizontal stepping with wall-slide and zero jump,
///   crouch-slide, roll, wallrun, ledge-vault, or air-control drift.
///
/// `ps.run_speed` must be the body's own run speed (its effects' and powers'),
/// not a KOTOR pace written over it for the JA step: the speed multiplier is
/// read from it.
///
/// `keyed` is true when a player's keys move the body. Only such a body goes
/// round the end of a wall it is pressed on (`round_wall_end`).
#[allow(clippy::too_many_arguments)]
pub fn step_grounded_actor(
    level: &super::Level,
    world: &dyn CollisionWorld,
    ps: &MotionState,
    fighter: &Fighter,
    command: &Command,
    keyed: bool,
    rates: Option<(f32, f32)>,
    (msec, now): (u32, u64),
    book: &rules::RuleBook,
) -> walk::Stepped {
    let dt_s = msec as f32 / 1000.0;
    let maxs_z = motion::STAND_HEIGHT;
    let running = command.buttons & buttons::WALKING == 0;

    // If airborne on entering `GroundNav` (e.g. switched mid-jump), fall straight
    // down onto the walkmesh floor with zero horizontal air-control drift rather
    // than instantaneously snapping down through the 0.9 m `step_down` window.
    let floor_here = floor_z_at(level, world, ps.origin, maxs_z, book);
    let unsupported =
        floor_here.is_none() && solid_floor_z_at(world, ps.origin, maxs_z, book).is_none();
    let airborne_above_floor = (ps.ground.is_none() || unsupported)
        && floor_here.is_none_or(|fz| ps.origin[2] > fz + (0.05 / UNIT));
    if airborne_above_floor && dt_s > 0.0 {
        let vz = (ps.velocity[2].fmin(0.0)) - ps.gravity * dt_s;
        let dz = vz * dt_s;
        let half = book.movement.body.half_width * UNIT;
        let shape = Shape::Upright(Extents {
            mins: [-half, -half, book.movement.body.sole_z * UNIT],
            maxs: [half, half, maxs_z * UNIT],
        });
        let from_m = math::scale(ps.origin, UNIT);
        let to_m = math::scale([ps.origin[0], ps.origin[1], ps.origin[2] + dz], UNIT);
        let trace = world.sweep(from_m, to_m, &shape, Contents::PLAYER_SOLID);
        let next = math::scale(trace.end, 1.0 / UNIT);
        let landed = trace.fraction < 1.0 && trace.plane.normal[2] >= motion::WALKABLE_NORMAL_Z;
        return walk::Stepped {
            origin: next,
            velocity: if landed { [0.0; 3] } else { [0.0, 0.0, vz] },
            yaw: ps.view[1],
            legs: Anim::BOTH_STAND1,
            bumped: None,
            door: None,
            pushed: None,
            slid: false,
            pass_through: false,
        };
    }

    let Some(([dx, dy], move_yaw)) = keyed_step(ps, fighter, command, rates, (dt_s, now), book)
    else {
        let clamped_z = floor_z_at(level, world, ps.origin, maxs_z, book).unwrap_or(ps.origin[2]);
        return walk::Stepped {
            origin: [ps.origin[0], ps.origin[1], clamped_z],
            velocity: [0.0; 3],
            yaw: ps.view[1],
            legs: Anim::BOTH_STAND1,
            bumped: None,
            door: None,
            pushed: None,
            slid: false,
            pass_through: false,
        };
    };

    let (mut next, hit_normal) = try_ground_step(level, world, ps.origin, dx, dy, maxs_z, book);
    let mut slid = false;
    let mut slide_ends = false;

    // If blocked or walkmesh-clamped on full step, project onto wall tangent or
    // axis-aligned slide so movement glides smoothly along walls & mesh edges.
    let dist_sq_xy = |p: [f32; 3]| {
        let px = p[0] - ps.origin[0];
        let py = p[1] - ps.origin[1];
        px * px + py * py
    };
    let moved_sq = dist_sq_xy(next);
    let want_sq = dx * dx + dy * dy;
    if want_sq > GROUND_NAV_MOVE_EPS && moved_sq < want_sq * 0.25 {
        if let Some(n) = hit_normal {
            let n_flat_len = (n[0] * n[0] + n[1] * n[1]).sqrt();
            if n_flat_len > 0.01 {
                let nx = n[0] / n_flat_len;
                let ny = n[1] / n_flat_len;
                let dot = dx * nx + dy * ny;
                if dot < 0.0 {
                    let sdx = dx - dot * nx;
                    let sdy = dy - dot * ny;
                    let (slide_pos, _) =
                        try_ground_step(level, world, ps.origin, sdx, sdy, maxs_z, book);
                    let slide_sq = dist_sq_xy(slide_pos);
                    if slide_sq > moved_sq {
                        next = slide_pos;
                        slid = true;
                        slide_ends = keyed
                            && slide_ends_near(level, world, slide_pos, [sdx, sdy], maxs_z, book);
                    }
                }
            }
        }
        // Walkmesh edge fallback: try X-only and Y-only projections.
        let best_sq = dist_sq_xy(next);
        if best_sq < want_sq * 0.1 {
            let (cand_x, _) = try_ground_step(level, world, ps.origin, dx, 0.0, maxs_z, book);
            let (cand_y, _) = try_ground_step(level, world, ps.origin, 0.0, dy, maxs_z, book);
            let sq_x = dist_sq_xy(cand_x);
            let sq_y = dist_sq_xy(cand_y);
            if sq_x >= sq_y && sq_x > best_sq {
                next = cand_x;
                slid = true;
            } else if sq_y > best_sq {
                next = cand_y;
                slid = true;
            }
        }
    }

    // A body its player's keys move goes round the end of the wall that
    // holds it, when that end is near (`round_wall_end`). The body does so
    // when the wall holds it almost still. It also does so when its slide
    // along the wall ends within half a body (`slide_ends_near`), because
    // such a slide leads nowhere.
    let best_sq = dist_sq_xy(next);
    if keyed
        && want_sq > GROUND_NAV_MOVE_EPS
        && (best_sq < want_sq * 0.1 || slide_ends)
        && let Some(normal) = hit_normal
        && let Some(around) =
            round_wall_end(level, world, ps.origin, [dx, dy], normal, maxs_z, book)
    {
        next = around;
        slid = true;
    }

    let vx = (next[0] - ps.origin[0]) / dt_s;
    let vy = (next[1] - ps.origin[1]) / dt_s;
    let mut vz = (next[2] - ps.origin[2]) / dt_s;
    // If the actor started off the walkmesh and just stepped off a raised prop
    // or ledge with no walkmesh or solid floor directly beneath it, let gravity
    // carry it smoothly down onto the floor below.
    if floor_here.is_none()
        && floor_z_at(level, world, next, maxs_z, book).is_none()
        && solid_floor_z_at(world, next, maxs_z, book).is_none()
    {
        let fall_vz = ps.velocity[2].fmin(0.0) - ps.gravity * dt_s;
        let dz = fall_vz * dt_s;
        let half = book.movement.body.half_width * UNIT;
        let shape = Shape::Upright(Extents {
            mins: [-half, -half, book.movement.body.sole_z * UNIT],
            maxs: [half, half, maxs_z * UNIT],
        });
        let from_m = math::scale(next, UNIT);
        let to_m = math::scale([next[0], next[1], next[2] + dz], UNIT);
        let drop = world.sweep(from_m, to_m, &shape, Contents::PLAYER_SOLID);
        next = math::scale(drop.end, 1.0 / UNIT);
        let landed = drop.fraction < 1.0 && drop.plane.normal[2] >= motion::WALKABLE_NORMAL_Z;
        vz = if landed { 0.0 } else { fall_vz };
    }
    let actual_speed = (vx * vx + vy * vy).sqrt();

    let yaw = turn_yaw_toward(ps.view[1], move_yaw, dt_s);

    let legs = if actual_speed <= 1.0 {
        Anim::BOTH_STAND1
    } else if running {
        Anim::BOTH_RUN1
    } else {
        Anim::BOTH_WALK1
    };

    walk::Stepped {
        origin: next,
        velocity: [vx, vy, vz],
        yaw,
        legs,
        bumped: None,
        door: None,
        pushed: None,
        slid,
        pass_through: false,
    }
}

/// Starts a deterministic ballistic `ForceLeap` arc for `SimCmd::ForceLeap`
/// toward melee range of `c.target` along clear walkable LOS.
pub(crate) fn start_force_leap(
    world: &mut World,
    actors: &BTreeMap<u32, Entity>,
    mod_index: u32,
    c: SimCmdForceLeap,
    now: u64,
) -> bool {
    let Some(&att_ent) = actors.get(&c.actor) else {
        return false;
    };
    let Some(&tgt_ent) = actors.get(&c.target) else {
        return false;
    };
    if c.actor == c.target {
        return false;
    }
    let leaps = &world.resource::<ActiveForceLeaps>().0;
    if leaps.len() >= MAX_FORCE_LEAPS && !leaps.contains_key(&c.actor) {
        return false;
    }
    let Some(att_f) = world.get::<Fighting>(att_ent) else {
        return false;
    };
    let Some(tgt_f) = world.get::<Fighting>(tgt_ent) else {
        return false;
    };
    if !att_f.0.alive()
        || !tgt_f.0.alive()
        || att_f.0.force.stunned(now)
        || att_f.0.saber.floored()
        || att_f.0.grapple.is_some()
    {
        return false;
    }
    let (Some(att_p), Some(tgt_p)) = (world.get::<Player>(att_ent), world.get::<Player>(tgt_ent))
    else {
        return false;
    };
    let start_origin = att_p.0.origin;
    let target_origin = tgt_p.0.origin;
    let delta = math::sub(target_origin, start_origin);
    let flat_dist_units = math::flat_length(delta);
    let dist_m = flat_dist_units * UNIT;
    let max_range = if c.range_m > 0.0 && c.range_m.is_finite() {
        c.range_m.fmin(FORCE_LEAP_MAX_RANGE_M)
    } else {
        FORCE_LEAP_MAX_RANGE_M
    };
    if dist_m < FORCE_LEAP_MIN_RANGE_M || dist_m > max_range {
        return false;
    }

    let eye = mind::eye(&att_p.0);
    let chest = mind::chest_of(&tgt_p.0, super::object_bulk(world.get::<Object>(tgt_ent)));
    let doors = super::sim_v7::collect_door_states(world);
    let level = world.resource::<Static>().0.clone();
    let book = std::sync::Arc::clone(&world.resource::<super::RuleBookRes>().0);
    if !level.sees(doors.as_deref(), eye, chest) {
        return false;
    }

    let mut flat = [delta[0], delta[1], 0.0];
    let flat_len = math::normalize(&mut flat);
    if flat_len <= GROUND_NAV_MOVE_EPS {
        return false;
    }

    // Landing spot: melee standoff in front of target, clamped onto walkmesh.
    let standoff_units = (FORCE_LEAP_STANDOFF_M / UNIT).fmin(flat_len * 0.5);
    let raw_land = [
        target_origin[0] - flat[0] * standoff_units,
        target_origin[1] - flat[1] * standoff_units,
        target_origin[2],
    ];
    let land_origin = if let Some(nav) = level.nav() {
        let soles_m = [
            raw_land[0] * UNIT,
            raw_land[1] * UNIT,
            (raw_land[2] + motion::SOLE_Z) * UNIT,
        ];
        if let Some(h_m) = nav.height(soles_m, 2.0, 2.0) {
            [
                raw_land[0],
                raw_land[1],
                h_m / UNIT + book.walking.walker.lift - motion::SOLE_Z,
            ]
        } else {
            walk::on_floor_with_rules(&level, target_origin, &book)
        }
    } else {
        level.with(doors.as_deref(), |cw| {
            let z = floor_z_at(&level, cw, raw_land, motion::STAND_HEIGHT, &book)
                .unwrap_or(target_origin[2]);
            [raw_land[0], raw_land[1], z]
        })
    };

    let travel_m = math::flat_distance(start_origin, land_origin) * UNIT;
    let duration_ms = ((travel_m / FORCE_LEAP_SPEED_MPS) * 1000.0)
        .round()
        .clamp(FORCE_LEAP_MIN_MS as f32, FORCE_LEAP_MAX_MS as f32) as u32;
    let raw_apex_m =
        (travel_m * FORCE_LEAP_APEX_RATIO).clamp(FORCE_LEAP_MIN_APEX_M, FORCE_LEAP_MAX_APEX_M);

    // Validate the parabolic leap trajectory against walls and ceilings before
    // committing so indoor corridors with low ceilings (like Endar Spire) fall
    // back to normal KOTOR running instead of slamming the ceiling repeatedly.
    // Use the upper-body box (`z >= 0.35 m`) so floor contact at takeoff and
    // landing never falsely trips `start_solid`.
    let half = book.movement.body.half_width * UNIT;
    let shape = Shape::Upright(Extents {
        mins: [-half, -half, 0.35],
        maxs: [half, half, motion::STAND_HEIGHT * UNIT],
    });
    let arc_clear = |apex_m: f32| -> bool {
        let apex_u = apex_m / UNIT;
        level.with(doors.as_deref(), |cw| {
            let mut prev = start_origin;
            for step in 1..=4 {
                let t = step as f32 / 4.0;
                let next = [
                    start_origin[0] + (land_origin[0] - start_origin[0]) * t,
                    start_origin[1] + (land_origin[1] - start_origin[1]) * t,
                    start_origin[2]
                        + (land_origin[2] - start_origin[2]) * t
                        + 4.0 * apex_u * t * (1.0 - t),
                ];
                let trace = cw.sweep(
                    math::scale(prev, UNIT),
                    math::scale(next, UNIT),
                    &shape,
                    Contents::PLAYER_SOLID,
                );
                if trace.start_solid || trace.fraction < 0.98 {
                    return false;
                }
                prev = next;
            }
            true
        })
    };
    let apex_m = if arc_clear(raw_apex_m) {
        raw_apex_m
    } else if raw_apex_m > 0.85 && arc_clear(0.85) {
        0.85
    } else {
        return false;
    };
    let apex_units = apex_m / UNIT;
    let yaw_deg = math::atan2_deg(flat[1], flat[0]);

    let arc = ForceLeapArc {
        actor: SimId(c.actor),
        target: SimId(c.target),
        start_origin,
        land_origin,
        start_ms: now,
        duration_ms,
        apex_units,
        yaw_deg,
        defender_grip: grip_of_entity(world, tgt_ent, now, &book),
        mod_index: mod_index.min(u32::from(u16::MAX)) as u16,
    };

    world
        .resource_mut::<ActiveForceLeaps>()
        .0
        .insert(c.actor, arc);
    world
        .resource_mut::<super::sim_v7::ModNavGoals>()
        .0
        .remove(&c.actor);
    world
        .resource_mut::<super::sim_v7::ModFacingGoals>()
        .0
        .remove(&c.actor);

    let dur_s = (duration_ms as f32 / 1000.0).fmax(0.05);
    let vx = (land_origin[0] - start_origin[0]) / dur_s;
    let vy = (land_origin[1] - start_origin[1]) / dur_s;
    let vz = (land_origin[2] - start_origin[2] + 4.0 * apex_units) / dur_s;

    // A player's body in `ground_nav` leaps apart from its camera's heading:
    // its view offset stays (`turn_body_toward`), so the leap does not turn
    // the camera.
    let keeps_heading = world
        .resource::<super::modes::ActiveSimModes>()
        .ground_nav()
        && seat_body(world, att_ent, SimId(c.actor));
    if let Some(mut p) = world.entity_mut(att_ent).get_mut::<Player>() {
        p.0.velocity = [vx, vy, vz];
        p.0.ground = None;
        if keeps_heading {
            p.0.view[1] = wrap_deg(yaw_deg);
        } else {
            p.0.face(yaw_deg);
        }
    }
    if let Some(mut f) = world.entity_mut(att_ent).get_mut::<Fighting>() {
        f.0.target = Some(SimId(c.target));
        f.0.combat_until = f.0.combat_until.max(now + crate::combat::COMBAT_MS);
        f.0.mind.walker = None;
    }
    super::sim_v7::ready_weapon_for_combat(world, att_ent);
    true
}

/// Whether a seat's player moves `entity` (`keyed_by`): the seat's own
/// body, or the companion the first seat leads.
fn seat_body(world: &World, entity: Entity, id: SimId) -> bool {
    let lent = super::lent(&world.resource::<super::scripts::Scripts>().state.party);
    let avatar = world.get::<super::Avatar>(entity).map(|avatar| avatar.0);
    super::keyed_by(avatar, id, lent).is_some()
}

/// Advances one tick of an active `ForceLeapArc`. Returns `true` on the exact
/// tick the leaper lands grounded on the walkmesh.
#[allow(clippy::too_many_arguments)]
pub(crate) fn step_force_leap(
    arc: ForceLeapArc,
    level: &super::Level,
    world: &dyn CollisionWorld,
    ps: &mut MotionState,
    fighter: &mut Fighter,
    now: u64,
    msec: u32,
    book: &rules::RuleBook,
) -> bool {
    let elapsed = now.saturating_sub(arc.start_ms);
    let dur = u64::from(arc.duration_ms.max(1));
    let t = (elapsed as f32 / dur as f32).clamp(0.0, 1.0);
    let dt_s = (msec as f32 / 1000.0).fmax(1e-4);

    let desired = [
        arc.start_origin[0] + (arc.land_origin[0] - arc.start_origin[0]) * t,
        arc.start_origin[1] + (arc.land_origin[1] - arc.start_origin[1]) * t,
        arc.start_origin[2]
            + (arc.land_origin[2] - arc.start_origin[2]) * t
            + 4.0 * arc.apex_units * t * (1.0 - t),
    ];

    let half = book.movement.body.half_width * UNIT;
    let shape = Shape::Upright(Extents {
        mins: [-half, -half, book.movement.body.sole_z * UNIT],
        maxs: [half, half, motion::STAND_HEIGHT * UNIT],
    });
    let trace = world.sweep(
        math::scale(ps.origin, UNIT),
        math::scale(desired, UNIT),
        &shape,
        Contents::PLAYER_SOLID,
    );
    let hit_wall = !trace.start_solid
        && trace.fraction < 1.0
        && trace.plane.normal[2] < motion::WALKABLE_NORMAL_Z;
    let next_pos = if hit_wall {
        math::scale(trace.end, 1.0 / UNIT)
    } else {
        desired
    };

    ps.face(arc.yaw_deg);
    ps.maxs_z = motion::STAND_HEIGHT;
    ps.flags &= !(motion_flags::DUCKED | motion_flags::KNOCKBACK_HOLD);

    if t >= 1.0 || hit_wall {
        let land_z = floor_z_at(level, world, next_pos, motion::STAND_HEIGHT, book)
            .unwrap_or(arc.land_origin[2]);
        ps.origin = [next_pos[0], next_pos[1], land_z];
        ps.velocity = [0.0; 3];
        ps.ground = Some(Ground::World);
        ps.in_air_anim = false;
        ps.takeoff_z = 0.0;
        ps.hold_ms = 0;
        ps.legs.anim = Anim::BOTH_STAND1;
        ps.flags |= motion_flags::CARRIED;
        fighter.combat_until = fighter.combat_until.max(now + crate::combat::COMBAT_MS);
        return true;
    }

    ps.velocity = [
        (next_pos[0] - ps.origin[0]) / dt_s,
        (next_pos[1] - ps.origin[1]) / dt_s,
        (next_pos[2] - ps.origin[2]) / dt_s,
    ];
    ps.origin = next_pos;
    ps.ground = None;
    ps.in_air_anim = true;
    ps.legs.anim = Anim::BOTH_JUMP1;
    false
}

/// Outcome of one `GroundNav` link crossing arc tick ([`step_link_arc`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LinkArcStep {
    /// Still advancing along the deterministic arc.
    InFlight,
    /// Landed cleanly on walkable floor at `crossing.land`.
    Landed,
    /// Struck a solid wall mid-arc and dropped down onto walkable floor.
    Aborted,
}

/// Advances one tick of a `GroundNav` off-mesh navigation link crossing arc
/// (`LinkKind::Jump` parabolic sweep or `LinkKind::Drop` gravity descent).
#[allow(clippy::too_many_arguments)]
pub(crate) fn step_link_arc(
    crossing: walk::LinkCrossing,
    level: &super::Level,
    world: &dyn CollisionWorld,
    ps: &mut MotionState,
    now: u64,
    msec: u32,
    book: &rules::RuleBook,
) -> LinkArcStep {
    let elapsed = now.saturating_sub(crossing.phase_since_ms);
    let dur = u64::from(crossing.arc_duration_ms.max(1));
    let t = (elapsed as f32 / dur as f32).clamp(0.0, 1.0);
    let dt_s = (msec as f32 / 1000.0).fmax(1e-4);

    let x = crossing.arc_start[0] + (crossing.land[0] - crossing.arc_start[0]) * t;
    let y = crossing.arc_start[1] + (crossing.land[1] - crossing.arc_start[1]) * t;
    let z0 = crossing.arc_start[2];
    let z1 = crossing.land[2];
    let z = match crossing.kind {
        collision::nav::LinkKind::Jump => {
            let z_peak = crossing
                .arc_apex_units
                .fmax(z0.fmax(z1) + book.walking.links.arc_lip_m / UNIT);
            let a = (z_peak - z0).fmax(0.0);
            let b = (z_peak - z1).fmax(0.0);
            let s = a.sqrt() + b.sqrt();
            if s > 1e-4 {
                let t_up = a.sqrt() / s;
                let arc = s * (t - t_up);
                z_peak - arc * arc
            } else {
                z0 + (z1 - z0) * t
            }
        }
        collision::nav::LinkKind::Drop => {
            if z1 < z0 {
                z0 + (z1 - z0) * t * t
            } else {
                z0 + (z1 - z0) * t
            }
        }
    };
    let desired = [x, y, z];

    let half = book.movement.body.half_width * UNIT;
    let shape = Shape::Upright(Extents {
        mins: [-half, -half, book.movement.body.sole_z * UNIT],
        maxs: [half, half, motion::STAND_HEIGHT * UNIT],
    });
    let trace = world.sweep(
        math::scale(ps.origin, UNIT),
        math::scale(desired, UNIT),
        &shape,
        Contents::PLAYER_SOLID,
    );
    let hit_wall = !trace.start_solid
        && trace.fraction < 1.0
        && trace.plane.normal[2] < motion::WALKABLE_NORMAL_Z;

    let dx = crossing.land[0] - crossing.arc_start[0];
    let dy = crossing.land[1] - crossing.arc_start[1];
    if dx * dx + dy * dy > 1e-6 {
        ps.face(math::atan2_deg(dy, dx));
    }
    ps.maxs_z = motion::STAND_HEIGHT;
    ps.flags &= !(motion_flags::DUCKED | motion_flags::KNOCKBACK_HOLD | motion_flags::ROLLING);

    if hit_wall {
        let hit_pos = math::scale(trace.end, 1.0 / UNIT);
        // Drop straight down from the wall impact to walkable floor.
        let down_from = math::scale(hit_pos, UNIT);
        let down_to = [down_from[0], down_from[1], down_from[2] - 20.0];
        let fall = world.sweep(down_from, down_to, &shape, Contents::PLAYER_SOLID);
        let dropped = math::scale(fall.end, 1.0 / UNIT);
        let floor_hit = floor_z_at(level, world, dropped, motion::STAND_HEIGHT, book);
        let walkable_fall =
            fall.fraction < 1.0 && fall.plane.normal[2] >= motion::WALKABLE_NORMAL_Z;
        let land_z = floor_hit
            .or_else(|| walkable_fall.then_some(dropped[2]))
            .unwrap_or(crossing.arc_start[2]);
        let safe_xy = if floor_hit.is_some() || walkable_fall {
            [dropped[0], dropped[1]]
        } else {
            [crossing.arc_start[0], crossing.arc_start[1]]
        };
        ps.origin = [safe_xy[0], safe_xy[1], land_z];
        ps.velocity = [0.0; 3];
        ps.ground = Some(Ground::World);
        ps.in_air_anim = false;
        ps.takeoff_z = 0.0;
        ps.hold_ms = 0;
        ps.legs.anim = Anim::BOTH_STAND1;
        ps.flags |= motion_flags::CARRIED;
        return LinkArcStep::Aborted;
    }

    if t >= 1.0 {
        let land_z = floor_z_at(level, world, crossing.land, motion::STAND_HEIGHT, book)
            .unwrap_or(crossing.land[2]);
        ps.origin = [crossing.land[0], crossing.land[1], land_z];
        ps.velocity = [0.0; 3];
        ps.ground = Some(Ground::World);
        ps.in_air_anim = false;
        ps.takeoff_z = 0.0;
        ps.hold_ms = 0;
        ps.legs.anim = Anim::BOTH_STAND1;
        ps.flags |= motion_flags::CARRIED;
        return LinkArcStep::Landed;
    }

    ps.velocity = [
        (desired[0] - ps.origin[0]) / dt_s,
        (desired[1] - ps.origin[1]) / dt_s,
        (desired[2] - ps.origin[2]) / dt_s,
    ];
    ps.origin = desired;
    ps.ground = None;
    ps.in_air_anim = true;
    ps.legs.anim = Anim::BOTH_JUMP1;
    LinkArcStep::InFlight
}

/// Records the landing combat exchange and `Acting` event when the `ForceLeap`
/// `arc` finishes landing on the walkmesh. If the leaper died in the air, no
/// exchange is recorded.
pub(crate) fn record_force_leap_landing(
    arc: &ForceLeapArc,
    attacker_grip: WeaponGripStyle,
    rounds_table: Option<&RoundsTable>,
    fighter: &mut Fighter,
    (active_exchanges, exchange_buf): (
        &mut ActiveCombatExchanges,
        &mut Vec<ModCombatExchangeEntry>,
    ),
    (now, tick): (u64, u64),
) {
    if !fighter.alive() {
        return;
    }
    let swing_row = rounds_table
        .and_then(|table| {
            rounds::feat_swing(
                crate::combat::sheet::feats::FORCE_JUMP[0],
                attacker_grip.wield_number(),
            )
            .and_then(|name| table.row(&name))
        })
        .unwrap_or(rounds::NONE);

    if swing_row < blows::ROWS {
        fighter.acting = Some(Acting {
            animation: blows::SWING + swing_row,
            since: now,
            ms: u32::from(FORCE_LEAP_EXCHANGE_MS),
            origin: crate::combat::idle::ActingOrigin::Combat,
        });
    }

    let exchange = CombatExchange {
        exchange_id: 0,
        kind: CombatExchangeKind::ForceLeap,
        attacker: arc.actor,
        defender: Some(arc.target),
        swing_row,
        answer_row: rounds::NONE,
        attacker_grip,
        defender_grip: arc.defender_grip,
        start_tick: tick,
        start_ms: now,
        hit_ms: FORCE_LEAP_HIT_MS,
        duration_ms: FORCE_LEAP_EXCHANGE_MS,
        flags: 0,
        bolt_style: 0,
        bolt_color: 0,
    };
    active_exchanges.push(exchange);
    super::sim_v7::push_capped_exchange(
        exchange_buf,
        ModCombatExchangeEntry {
            mod_index: arc.mod_index,
            at_ms: now,
            attacker: arc.actor.0,
            target: arc.target.0,
            swing_row,
            answer_row: rounds::NONE,
            hit_ms: FORCE_LEAP_HIT_MS,
            duration_ms: FORCE_LEAP_EXCHANGE_MS,
            ranged_bolt: false,
            bolt_style: 0,
            bolt_color: 0,
        },
    );
}

/// Ends every active `ForceLeap` ballistic arc at a mode switch
/// (`modes::transition`, step 5) and clears each leaper's upward speed in both
/// directions so the character falls normally instead of launching upward.
pub(crate) fn cancel_all_force_leaps(world: &mut World) {
    let leapers: Vec<u32> = {
        let mut leaps = world.resource_mut::<ActiveForceLeaps>();
        let ids = leaps.0.keys().copied().collect();
        leaps.0.clear();
        ids
    };
    if leapers.is_empty() {
        return;
    }
    let mut q = world.query::<(&super::Id, &mut Player)>();
    for (id, mut player) in q.iter_mut(world) {
        if leapers.contains(&id.0.0) && player.0.velocity[2] > 0.0 {
            player.0.velocity[2] = 0.0;
        }
    }
}

/// Sanitizes physics and navigation state on a live mid-motion locomotion mode
/// transition (`GroundNav <-> JaDefault`).
///
/// Preserves position (`origin`), facing (`view[1]`), and grounded state,
/// clamps/damps velocity cleanly, zeroes upward speed in both directions, and
/// leaves zero stuck physics or crouch/air flags. Mod goals and Force leaps
/// are handled by earlier and later steps of `modes::transition`.
pub(crate) fn on_locomotion_mode_switch(world: &mut World, entering_ground_nav: bool) {
    let book = std::sync::Arc::clone(&world.resource::<super::RuleBookRes>().0);
    let level = world.resource::<super::Static>().0.clone();
    let max_speed_units = if entering_ground_nav {
        (DEFAULT_KOTOR_RUN_MPS * book.walking.pace.most_multiplier) / UNIT
    } else {
        book.movement.ground.base_speed * book.walking.pace.most_multiplier
    };

    // Cancel any active navigation link crossings cleanly before sanitizing
    // physics so actors switching mid-jump or mid-drop recover onto walkable
    // floor with zero stuck flags.
    let had_link: BTreeMap<u32, walk::LinkCrossing> = world
        .get_resource_mut::<ActiveLinkCrossings>()
        .map_or_else(BTreeMap::new, |mut crossings| {
            std::mem::take(&mut crossings.0)
        });

    let mut q = world.query::<(&super::Id, &mut Player, &mut Fighting)>();
    for (id, mut player, mut fighting) in q.iter_mut(world) {
        let ps = &mut player.0;
        // A pushed body stops where it is. The other way to move does not
        // slide a body (`world::slide`).
        super::slide::end(ps);
        let was_crossing = had_link
            .get(&id.0.0)
            .is_some_and(|c| c.phase != walk::LinkPhase::Approach)
            || fighting.0.mind.walker.is_some_and(|w| w.is_crossing_link());
        // Clamp horizontal velocity cleanly; zero vertical velocity when
        // grounded or rising in either direction so gravity settles cleanly.
        let horiz = (ps.velocity[0] * ps.velocity[0] + ps.velocity[1] * ps.velocity[1]).sqrt();
        if horiz > max_speed_units && horiz > GROUND_NAV_MOVE_EPS {
            let scale = max_speed_units / horiz;
            ps.velocity[0] *= scale;
            ps.velocity[1] *= scale;
        }
        if ps.ground.is_some() || ps.velocity[2] > 0.0 {
            ps.velocity[2] = 0.0;
        }
        // If switched mid-link-crossing while airborne, settle cleanly onto the
        // link's walkable interior floor (the nearer of `land` or a stepped-back
        // spot behind `leave`, falling back to nearest NavMesh floor) so the
        // actor never hangs half off a cliff edge or falls into the void.
        if was_crossing && ps.ground.is_none() {
            let mut recovered = None;
            if let Some(crossing) = had_link.get(&id.0.0).copied() {
                let d_leave = math::flat_distance(ps.origin, crossing.leave);
                let d_land = math::flat_distance(ps.origin, crossing.land);
                let chosen = if d_land < d_leave {
                    crossing.land
                } else {
                    let dx = crossing.land[0] - crossing.leave[0];
                    let dy = crossing.land[1] - crossing.leave[1];
                    let len = (dx * dx + dy * dy).sqrt().fmax(f32::EPSILON);
                    let back = [
                        crossing.leave[0] - (dx / len) * 24.0,
                        crossing.leave[1] - (dy / len) * 24.0,
                        crossing.leave[2],
                    ];
                    let leave_soles = [
                        crossing.leave[0] * UNIT,
                        crossing.leave[1] * UNIT,
                        (crossing.leave[2] + motion::SOLE_Z) * UNIT,
                    ];
                    let back_soles = [
                        back[0] * UNIT,
                        back[1] * UNIT,
                        (back[2] + motion::SOLE_Z) * UNIT,
                    ];
                    if level
                        .nav()
                        .is_some_and(|nav| nav.keeps_to(leave_soles, back_soles))
                    {
                        back
                    } else {
                        crossing.leave
                    }
                };
                recovered = Some(chosen);
            } else if let Some(nav) = level.nav()
                && let Some(spot_m) = nav.nearest_profile(
                    [
                        ps.origin[0] * UNIT,
                        ps.origin[1] * UNIT,
                        (ps.origin[2] + motion::SOLE_Z) * UNIT,
                    ],
                    10.0,
                    10.0,
                    10.0,
                    collision::nav::NavProfile::Walkmesh,
                )
            {
                recovered = Some(walk::floor_to_origin(spot_m));
            }
            if let Some(mut spot) = recovered {
                spot[2] += book.walking.walker.lift;
                ps.origin = spot;
                ps.velocity = [0.0; 3];
                ps.ground = Some(Ground::World);
            }
        }
        clear_old_locomotion(ps, &mut fighting.0, entering_ground_nav);
    }
}

/// Clears what the old locomotion mode left on one character. That is the
/// crouch, jump, carry and knockback state, the animation and the walk under
/// way, so neither mode inherits stuck physics flags. `ps.view` stays
/// bit-exact.
pub(super) fn clear_old_locomotion(
    ps: &mut MotionState,
    fighter: &mut Fighter,
    entering_ground_nav: bool,
) {
    ps.flags &= !(motion_flags::CARRIED
        | motion_flags::DUCKED
        | motion_flags::JUMP_PRESSED
        | motion_flags::KNOCKBACK_HOLD);
    ps.maxs_z = motion::STAND_HEIGHT;
    ps.in_air_anim = false;
    ps.takeoff_z = 0.0;
    ps.hold_ms = 0;
    ps.jam = Default::default();
    if !entering_ground_nav {
        // In `ground_nav` the body turns (`view`) on its own, apart from
        // the heading in its commands. Jedi Academy's step sets the view
        // from the commands every tick, so without this the body would
        // snap to the camera's heading on the first JA tick. Recomputing
        // `view_offset` from the current view absorbs the difference, so
        // the body keeps facing the same way.
        ps.set_view(ps.view);
    }
    stand_for_new_mode(ps, fighter);
    fighter.mind.walker = None;
}

/// Puts a living character's legs and torso in the plain stand at a switch
/// between the two locomotion modes, in both directions. A roll or a roll
/// stab under way ends there, and the rolling flag clears. Both timers
/// clear, so the new mode's first step picks the stand, the guard stance or
/// the gait that fits the character. A dead or knocked-down character keeps
/// its animation, because that animation shows its state.
fn stand_for_new_mode(ps: &mut MotionState, fighter: &Fighter) {
    ps.flags &= !motion_flags::ROLLING;
    if !fighter.alive() || fighter.saber.floored() {
        return;
    }
    for part in [&mut ps.legs, &mut ps.torso] {
        part.anim = Anim::BOTH_STAND1;
        part.timer = 0;
    }
}

/// Whether `entity`'s legs walk or run (`BOTH_WALK1`, or any run cycle).
/// KOTOR shows no reaction clip on a creature that walks or runs when a
/// blow or a shot meets it, because its walk and run clips do not loop
/// (`CSWCCreature::AddFireForgetAnimation`).
pub(crate) fn walks_or_runs(world: &World, entity: Entity) -> bool {
    world
        .get::<Player>(entity)
        .is_some_and(|player| walks_or_runs_motion(&player.0))
}

/// Extracts `WeaponGripStyle` for `entity` in `world` (using effective `Sheet`).
pub(crate) fn grip_of_entity(
    world: &World,
    entity: Entity,
    now: u64,
    book: &rules::RuleBook,
) -> WeaponGripStyle {
    let worn = super::sheet_of(
        world.get::<PlayerSheet>(entity),
        world.get::<Object>(entity),
    );
    let effective = match world.get::<Fighting>(entity) {
        Some(f) => effects::sheet_now_with_rules(worn, &f.0, now, book),
        None => worn,
    };
    WeaponGripStyle::from_sheet(&effective, creature_model(world.get::<Object>(entity)))
}
