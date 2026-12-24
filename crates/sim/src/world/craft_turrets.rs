//! The turrets of crafts, and the AI gunners who fire them.
//!
//! All turrets of a seat point the same way (`SeatState::aim`), along the axes of the
//! craft. They turn no faster than the slowest of them can. A player in the seat aims
//! with the view ([`follow`]). A seat without a player can have an AI gunner
//! (`craft_sky::Gunning`). Now and then the gunner picks a target ([`choose`]), which only
//! the authority does. In every tick it aims ahead of the target and fires when the
//! turret points there ([`shoot`]).

use sim_core::math::{Vec3, dot, fmax, mad, scale};
use sim_core::{CraftPos, SimRng};
use sim_world::Clock;
use sim_world::contacts::Contacts;
use sim_world::craft::{RigidState, SeatState};
use vehicle_api::{
    GunnerView, Prey, VehicleDef, aim_at, aimed, apart, facing, meeting, turned_towards,
};

use super::craft_sky::{Barrel, Flight, Flown, Gunning, Known};

/// The steps of a full turn in `SeatState::error`.
const STEPS_PER_DEG: f32 = 65_536.0 / 360.0;

/// The turrets of the seat `nth` turn towards `wanted` for `msec`. It is a direction
/// along the axes of the craft with the length 1.
fn turn(vehicle: &VehicleDef, nth: usize, aim: [i16; 2], wanted: Vec3, msec: u32) -> [i16; 2] {
    let Some(deg_s) = vehicle.turret_deg_s(nth) else {
        return aim;
    };
    let most = deg_s * msec as f32 / 1_000.0;
    aim_at(turned_towards(aimed(aim), wanted, most))
}

/// Where the turrets of the seat `nth` point after `msec` when a player looks in the
/// direction `view`, which is the pitch and the yaw in degrees. A positive pitch looks
/// down. The view does not turn with the craft, so the player can keep an eye on
/// somebody while the ship turns.
pub(super) fn follow(
    vehicle: &VehicleDef,
    (nth, aim): (usize, [i16; 2]),
    (body, view): (&RigidState, [f32; 2]),
    msec: u32,
) -> [i16; 2] {
    let wanted = body.rot.inverse().turn_f32(facing(-view[0], view[1]));
    turn(vehicle, nth, aim, wanted, msec)
}

/// The way from the gun `barrel` of a craft at `own` to `target`, and how far away
/// that is.
fn way_to(own: &RigidState, barrel: &Barrel<'_>, target: &RigidState) -> Option<(Vec3, f32)> {
    let from = CraftPos::from_metres(own.point(barrel.hardpoint.record.at))?;
    let way = target.pos.minus(from);
    Some((way, dot(way, way).sqrt()))
}

/// The gunners of the craft `own` pick their targets. Returns the state of each of
/// their seats with the new target. Between two looks `since_ms` go by.
pub(super) fn choose(
    (clock, since_ms): (&Clock, u64),
    (flight, contacts): (&Flight<'_>, &Contacts),
    own: &Flown<'_>,
    dice: &mut SimRng,
) -> Vec<(usize, SeatState)> {
    if own.gunners.is_empty() {
        return Vec::new();
    }
    let known = Known::by(contacts, own);
    let foes: Vec<&Flown<'_>> = (flight.list.iter())
        .filter(|other| !other.seen.is_disabled && flight.attacks(own, other))
        .filter(|other| known.has(other.seen.id))
        .collect();
    let picks = |gunning: &Gunning<'_>| {
        let record = &gunning.gunner.record;
        // How far away `foe` is for the gun that is closest to its reach, when a gun
        // can hit it at all.
        let far = |foe: &Flown<'_>| {
            (gunning.guns.iter())
                .filter_map(|gun| {
                    let (way, far) = way_to(&own.seen.body, gun, &foe.seen.body)?;
                    let share = far / fmax(gun.reach.reach_m * record.range_share, 1.0);
                    let way = scale(way, 1.0 / fmax(far, f32::MIN_POSITIVE));
                    let way = own.seen.body.rot.inverse().turn_f32(way);
                    (share <= 1.0 && gun.hardpoint.turned_to(way).1).then_some(share)
                })
                .reduce(sim_core::math::fmin)
        };
        let found: Vec<Prey> = (foes.iter())
            .filter_map(|foe| {
                let target = foe.pilot.and_then(|pilot| pilot.target);
                Some(Prey {
                    id: foe.seen.id,
                    far_share: far(foe)?,
                    attacks_us: target == Some(own.seen.id),
                    hull_share: foe.hull_share,
                })
            })
            .collect();
        gunning.gunner.policy.choose(&GunnerView {
            record,
            now: gunning.state.prey,
            found: &found,
        })
    };
    let mut chosen = Vec::with_capacity(own.gunners.len());
    for gunning in &own.gunners {
        let mut state = gunning.state;
        let prey = picks(gunning);
        let turn_ms = u64::from(gunning.gunner.record.reaction_ms.max(1));
        let is_later = clock.time_ms / turn_ms != clock.time_ms.saturating_sub(since_ms) / turn_ms;
        if prey.is_some() && (prey != state.prey || is_later) {
            let most = gunning.aim_error_deg * STEPS_PER_DEG;
            state.error = [0; 2].map(|_: i16| (most * signed(dice)) as i16);
        }
        state.prey = prey;
        chosen.push((gunning.seat, state));
    }
    chosen
}

/// The gunner of a seat of the craft `own` turns the turrets for `msec` and fires. Returns
/// the new state of the seat.
///
/// Without a target the turrets go back to where they point in a new craft.
pub(super) fn shoot(
    msec: u32,
    flight: &Flight<'_>,
    own: &Flown<'_>,
    gunning: &Gunning<'_>,
) -> SeatState {
    let mut state = gunning.state;
    state.fires = 0;
    let (vehicle, body) = (own.seen.vehicle, &own.seen.body);
    let turned = |aim: [i16; 2], wanted: Vec3| turn(vehicle, gunning.seat, aim, wanted, msec);
    let target = (state.prey.and_then(|prey| flight.find(prey)))
        .filter(|target| !target.seen.is_disabled)
        .map(|target| &target.seen.body);
    let Some(target) = target else {
        state.aim = turned(state.aim, aimed(vehicle.first_aim(gunning.seat)));
        return state;
    };
    // Where `gun` has to point, along the axes of the craft, and how far away the
    // target is.
    let ahead = |gun: &Barrel<'_>| {
        let (way, far) = way_to(body, gun, target)?;
        let own = body.velocity_at(gun.hardpoint.record.at);
        let away = sim_core::math::sub(target.vel, own);
        let meets = mad(way, meeting(way, away, gun.reach.speed_m_s), away);
        let long = dot(meets, meets).sqrt();
        let [up, left] = aim_at(body.rot.inverse().turn_f32(meets));
        let [aside, above] = state.error;
        let wanted = aimed([up.wrapping_add(above), left.wrapping_add(aside)]);
        (long > 0.0).then_some((wanted, far))
    };
    // All turrets of the seat point the same way, so the first one counts.
    if let Some((wanted, _)) = gunning.guns.iter().find_map(ahead) {
        state.aim = turned(state.aim, wanted);
    }
    let points = aimed(state.aim);
    let record = &gunning.gunner.record;
    for gun in &gunning.guns {
        let Some((wanted, far)) = ahead(gun) else {
            continue;
        };
        let (along, in_arc) = match vehicle.turns(gunning.seat) {
            true => gun.hardpoint.turned_to(points),
            false => (gun.hardpoint.along(), true),
        };
        let has_lock = !gun.is_launcher || gunning.locked == state.prey.map(|id| (id, gun.fires));
        if in_arc
            && has_lock
            && far <= gun.reach.reach_m * record.range_share
            && apart(along, wanted) <= record.fire_angle_deg
        {
            state.fires |= gun.fires;
        }
    }
    state
}

/// A number from -1 to 1.
fn signed(dice: &mut SimRng) -> f32 {
    const STEPS: u32 = 2_001;
    dice.below(STEPS) as f32 / 1_000.0 - 1.0
}
