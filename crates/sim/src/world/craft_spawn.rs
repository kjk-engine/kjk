//! Vehicles that a player calls into the area with the console's `vehicle` and
//! `wingman` commands (`CheatOrder::Vehicle`), and other parts for a vehicle with the
//! `refit` command (`CheatOrder::Refit`).

use bevy_ecs::prelude::World;
use collision::{CollisionWorld, Contents, Extents, UNIT};
use sim_core::math::{Vec3, add, scale};
use sim_core::{CraftPos, DetQuat, InternId, Medium, PartInstanceId, SimId};
use sim_world::Id;
use sim_world::craft::{
    AttachSlot, Attached, CellPhysics, CraftBody, CraftPilot, CraftSystems, RigidState, Seats, Wing,
};
use space_api::records::LandingRecord;
use vehicle_api::{VehicleDef, turned};

use super::cheats::Outcome;
use super::craft_around::{Hull, is_free};
use super::craft_seats::standing_at;
use super::{Level, Object, Player, RuleBookRes, Static, crafts};
use crate::action::Call;
use crate::combat::sheet::factions;
use crate::input::Seat;
use crate::math::sin_cos_deg;
use crate::notice::{Notice, Notices};

/// The directions in which a place is looked for, in degrees to the left of
/// where the player faces.
const TURNS_DEG: [f32; 8] = [0.0, 45.0, -45.0, 90.0, -90.0, 135.0, -135.0, 180.0];

/// How far above and below the player's soles the ground is looked for.
const GROUND_M: f32 = 4.0;

/// How far above the ground the hull is when the vehicle appears.
const LIFT_M: f32 = 0.15;

/// How high above the soles the way to the new vehicle has to be free.
const CHEST_M: f32 = 1.0;

/// The formation of the vehicles that come together.
const FORMATION: &str = "kjk.vehicles:formation/arrowhead";

/// One of the vehicles that a player asked for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Called {
    /// The number that the vehicle gets.
    pub id: SimId,
    /// The number of the first vehicle that came with the same order.
    pub first: SimId,
    pub call: Call,
    /// The character of the player.
    pub who: SimId,
    /// Who asked for them.
    pub seat: Seat,
    /// Where that player's character stands, in metres, and where it faces, in
    /// degrees.
    pub at: Vec3,
    pub yaw: f32,
}

/// Puts the vehicle in front of the player's character. When it has no room there, it
/// goes to the nearest side of the character that has. The player is told when there
/// is no room at all, or when the vehicle cannot move here. A station cannot move
/// anywhere, so it can be put everywhere.
///
/// Vehicles with AI pilots that come together are a squad, and the first one leads it.
/// Allies follow the ship that the player sits in instead. A vehicle with a leader goes
/// to its place in the formation, and it does not come when that has no room.
pub(super) fn call_in(world: &mut World, called: &Called) {
    let level = world.resource::<Static>().0.clone();
    let medium = world.resource::<CellPhysics>().medium;
    let Some((vehicle, parts)) = level.vehicles().named(called.call.vehicle) else {
        return;
    };
    let leader = match called.call {
        Call { pilot: None, .. } => None,
        Call { is_ally: true, .. } => ship_of(world, called.who),
        _ => None,
    };
    let is_first = called.id == called.first;
    let wing = (leader.or((!is_first).then_some(called.first))).map(|leader| Wing {
        leader,
        slot: free_slot(world, leader),
        formation: InternId::of(FORMATION),
    });
    let room = match wing {
        Some(wing) => formed_up(world, called, vehicle, &wing),
        None => place(world, called, vehicle),
    };
    let room = if vehicle.is_fixed() || vehicle.tuning(medium) != InternId::NONE {
        room.ok_or(Outcome::NoRoom)
    } else {
        Err(Outcome::WrongPlace)
    };
    let body = match room {
        Ok(body) => body,
        Err(outcome) => {
            if is_first {
                let told = (called.seat, Notice::Cheat(outcome));
                world.resource_mut::<Notices>().0.push(told);
            }
            return;
        }
    };
    // The universe gives the parts their permanent numbers after the tick
    // (`Universe::number_new_parts`).
    let fitted = (vehicle, parts);
    let mut craft = (level.vehicles()).craft_with(fitted, body, medium, PartInstanceId::default);
    craft.pilot = (called.call.pilot).map(|pilot| CraftPilot {
        party: called.call.is_ally,
        wing,
        ..CraftPilot::new(pilot, factions::HOSTILE_1)
    });
    let mut em = world.spawn(Id(called.id));
    crafts::put(&mut em, Some(&craft));
}

/// The craft that the character `who` sits in.
fn ship_of(world: &mut World, who: SimId) -> Option<SimId> {
    let mut crafts = world.query::<(&Id, &CraftBody, &Seats)>();
    (crafts.iter(world))
        .find(|(.., seats)| seats.of(who).is_some())
        .map(|(id, ..)| id.0)
}

/// The place behind the last one that somebody has in the squad of `leader`.
pub(super) fn free_slot(world: &mut World, leader: SimId) -> u8 {
    let mut pilots = world.query::<&CraftPilot>();
    let last = (pilots.iter(world))
        .filter_map(|pilot| pilot.wing)
        .filter(|wing| wing.leader == leader)
        .map(|wing| wing.slot)
        .max();
    last.unwrap_or(0).saturating_add(1)
}

/// Other parts that a player asked for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Refitted {
    /// The player's character.
    pub who: SimId,
    /// The record of a set of parts, or of a vehicle for its usual parts.
    pub parts: InternId,
    /// Who asked for it.
    pub seat: Seat,
}

/// Changes the parts of the vehicle that the player's character sits in. The player
/// is told when the parts are for another vehicle.
pub(super) fn refit(world: &mut World, asked: &Refitted) {
    let level = world.resource::<Static>().0.clone();
    let catalog = level.vehicles();
    let Some((vehicle, parts)) = catalog.named(asked.parts) else {
        return;
    };
    let mut crafts = world.query::<(&CraftBody, &Seats, &mut CraftSystems)>();
    let own = (crafts.iter_mut(world))
        .find(|(craft, seats, _)| craft.class == vehicle.id && seats.of(asked.who).is_some());
    // The records were checked when the game read them, so the parts fit.
    let done = own.is_some_and(|(.., mut systems)| {
        (catalog.refit(vehicle, &mut systems, parts, PartInstanceId::default)).is_ok()
    });
    if !done {
        let told = (asked.seat, Notice::Cheat(Outcome::WrongVehicle));
        world.resource_mut::<Notices>().0.push(told);
    }
}

/// Where the vehicle has room at its place in the formation of `wing`. On a planet it
/// stands on the ground there.
fn formed_up(
    world: &mut World,
    called: &Called,
    vehicle: &VehicleDef,
    wing: &Wing,
) -> Option<RigidState> {
    let level = world.resource::<Static>().0.clone();
    let mut crafts = world.query::<(&Id, &CraftBody)>();
    let leader = crafts.iter(world).find(|(id, _)| id.0 == wing.leader)?.1;
    let formation = level.vehicles().formation(wing.formation)?;
    let to = formation.place(wing.slot, &leader.body)?;
    let hulls = hulls(world, &level);
    let is_in_space = world.resource::<CellPhysics>().medium == Medium::Vacuum;
    let mut objects = world.query::<&Object>();
    let states = level.states((objects.iter(world)).map(|object| (object.index, &object.state)));
    level.with(states.as_deref(), |collision| {
        let middle = to.at.metres_f32();
        let height = if is_in_space {
            middle[2]
        } else {
            clear_height(collision, vehicle, to.rot, middle)
        };
        let middle = [middle[0], middle[1], height];
        let body = RigidState {
            vel: to.vel,
            ..RigidState::at(CraftPos::from_metres(middle.map(f64::from))?, to.rot)
        };
        let hull = Hull::of(called.who, vehicle, &body);
        let from = add(called.at, [0.0, 0.0, CHEST_M]);
        let is_clear = is_free(collision, &hull, from, middle)
            && !hulls.iter().any(|other| other.touches(&hull));
        is_clear.then_some(body)
    })
}

/// Where the craft `id` stands when it lands at `landing` in this cell. It comes from
/// another cell and is of the class `class`. There is no answer while another craft is in
/// its way.
pub(crate) fn landed(
    world: &mut World,
    (id, class): (SimId, InternId),
    landing: &LandingRecord,
) -> Option<RigidState> {
    let level = world.resource::<Static>().0.clone();
    let vehicle = level.vehicles().vehicle(class)?;
    let hulls = hulls(world, &level);
    let mut objects = world.query::<&Object>();
    let states = level.states((objects.iter(world)).map(|object| (object.index, &object.state)));
    let rot = turned([landing.facing_deg, 0.0, 0.0]);
    let above = sim_core::math::fmax(LIFT_M - vehicle.bounds.0[2], vehicle.rest_height);
    level.with(states.as_deref(), |collision| {
        // The ground under the ends of a large ship can be higher than under its middle.
        let highest = clear_height(collision, vehicle, rot, landing.at);
        let height = sim_core::math::fmax(highest, landing.at[2] + above);
        let middle = [landing.at[0], landing.at[1], height].map(f64::from);
        let body = RigidState::at(CraftPos::from_metres(middle)?, rot);
        let hull = Hull::of(id, vehicle, &body);
        (!hulls.iter().any(|other| other.touches(&hull))).then_some(body)
    })
}

/// The hulls of all vehicles.
pub(super) fn hulls<'l>(world: &mut World, level: &'l Level) -> Vec<Hull<'l>> {
    (world.query::<(&Id, &CraftBody)>().iter(world))
        .filter_map(|(id, craft)| {
            let def = level.vehicles().vehicle(craft.class)?;
            Some(Hull::of(id.0, def, &craft.body))
        })
        .collect()
}

/// Where the vehicle has room.
fn place(world: &mut World, called: &Called, vehicle: &VehicleDef) -> Option<RigidState> {
    let level = world.resource::<Static>().0.clone();
    let gap = world.resource::<RuleBookRes>().0.vehicles.console.gap_m;
    let (low, high) = vehicle.bounds;
    let reach = |axis: usize| sim_core::math::fmax(-low[axis], high[axis]);
    let away = (reach(0) * reach(0) + reach(1) * reach(1)).sqrt() + gap;
    let hulls = hulls(world, &level);
    let people: Vec<(Vec3, Vec3)> = (world.query::<(&Player, Option<&Attached>)>().iter(world))
        .filter(|(_, on)| on.is_none_or(|on| !matches!(on.slot, AttachSlot::Seat(_))))
        .map(|(player, _)| standing_at(scale(player.0.origin, UNIT)))
        .collect();
    let mut objects = world.query::<&Object>();
    let states = level.states((objects.iter(world)).map(|object| (object.index, &object.state)));
    let rot = turned([called.yaw, 0.0, 0.0]);
    // Wheels and legs reach further down than the hull.
    let above = sim_core::math::fmax(LIFT_M - low[2], vehicle.rest_height);
    level.with(states.as_deref(), |collision| {
        TURNS_DEG.into_iter().find_map(|turn| {
            let (sin, cos) = sin_cos_deg(called.yaw + turn);
            let beside = add(called.at, [cos * away, sin * away, 0.0]);
            let ground = ground_at(collision, beside);
            let try_at = |height: f32| {
                let middle = [beside[0], beside[1], height];
                let body = RigidState::at(CraftPos::from_metres(middle.map(f64::from))?, rot);
                let hull = Hull::of(called.who, vehicle, &body);
                let chest = add(called.at, [0.0, 0.0, CHEST_M]);
                let free = is_free(collision, &hull, chest, middle)
                    && !hulls.iter().any(|other| other.touches(&hull))
                    && !people.iter().any(|(low, high)| hull.is_in(*low, *high));
                free.then_some(body)
            };
            // The ground under the ends of a large vehicle can be higher than under its
            // middle.
            try_at(ground + above).or_else(|| {
                let highest = clear_height(collision, vehicle, rot, beside);
                try_at(sim_core::math::fmax(highest, ground + above))
            })
        })
    })
}

/// How high the middle of the vehicle has to be over `beside` so that no part of its
/// hull is in the ground.
fn clear_height(
    world: &dyn CollisionWorld,
    vehicle: &VehicleDef,
    rot: DetQuat,
    beside: Vec3,
) -> f32 {
    let bumpers = vehicle.bumpers.iter().map(|bumper| {
        let [x, y, z] = rot.turn_f32(bumper.at);
        ground_at(world, add(beside, [x, y, 0.0])) + bumper.radius + LIFT_M - z
    });
    bumpers.fold(f32::NEG_INFINITY, sim_core::math::fmax)
}

/// How high the ground is near the height of `at`, or that height when there is
/// none, as in space.
fn ground_at(world: &dyn CollisionWorld, at: Vec3) -> f32 {
    let from = add(at, [0.0, 0.0, GROUND_M]);
    let to = add(at, [0.0, 0.0, -GROUND_M]);
    let hit = world.trace(from, to, &Extents::POINT, Contents::PLAYER_SOLID);
    if hit.fraction < 1.0 && !hit.start_solid {
        hit.end[2]
    } else {
        at[2]
    }
}
