//! A vehicle that a player calls into the area with the console's `vehicle`
//! command (`CheatOrder::Vehicle`).

use bevy_ecs::prelude::World;
use collision::{CollisionWorld, Contents, Extents, UNIT};
use sim_core::math::{Vec3, add, scale};
use sim_core::{CraftPos, InternId, PartInstanceId, SimId};
use sim_world::Id;
use sim_world::craft::{AttachSlot, Attached, CellPhysics, CraftBody, CraftPilot, RigidState};
use vehicle_api::{VehicleDef, turned};

use super::cheats::Outcome;
use super::craft_around::{Hull, is_free};
use super::craft_seats::standing_at;
use super::{Object, Player, RuleBookRes, Static, crafts};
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

/// A vehicle that a player asked for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Called {
    /// The number that the vehicle gets.
    pub id: SimId,
    /// The vehicle's record.
    pub vehicle: InternId,
    /// The record of the AI pilot who flies it, as an enemy of the party.
    pub pilot: Option<InternId>,
    /// Who asked for it.
    pub seat: Seat,
    /// Where that player's character stands, in metres, and where it faces, in
    /// degrees.
    pub at: Vec3,
    pub yaw: f32,
}

/// Puts the vehicle in front of the player's character. When it has no room
/// there, it goes to the nearest side of the character that has. The player is
/// told when there is no room at all, or when the vehicle cannot move here. A
/// station cannot move anywhere, so it can be put everywhere.
pub(super) fn call_in(world: &mut World, called: &Called) {
    let level = world.resource::<Static>().0.clone();
    let medium = world.resource::<CellPhysics>().medium;
    let Some(vehicle) = level.vehicles().vehicle(called.vehicle) else {
        return;
    };
    let place = if vehicle.is_fixed() || vehicle.tuning(medium) != InternId::NONE {
        place(world, called, vehicle).ok_or(Outcome::NoRoom)
    } else {
        Err(Outcome::WrongPlace)
    };
    let body = match place {
        Ok(body) => body,
        Err(outcome) => {
            let told = (called.seat, Notice::Cheat(outcome));
            world.resource_mut::<Notices>().0.push(told);
            return;
        }
    };
    // The universe gives the parts their permanent numbers after the tick
    // (`Universe::number_new_parts`).
    let mut craft = (level.vehicles()).new_craft(vehicle, body, medium, PartInstanceId::default);
    craft.pilot = (called.pilot).map(|pilot| CraftPilot::new(pilot, factions::HOSTILE_1));
    let mut em = world.spawn(Id(called.id));
    crafts::put(&mut em, Some(&craft));
}

/// Where the vehicle has room.
fn place(world: &mut World, called: &Called, vehicle: &VehicleDef) -> Option<RigidState> {
    let level = world.resource::<Static>().0.clone();
    let gap = world.resource::<RuleBookRes>().0.vehicles.console.gap_m;
    let (low, high) = vehicle.bounds;
    let reach = |axis: usize| sim_core::math::fmax(-low[axis], high[axis]);
    let away = (reach(0) * reach(0) + reach(1) * reach(1)).sqrt() + gap;
    let hulls: Vec<Hull> = (world.query::<(&Id, &CraftBody)>().iter(world))
        .filter_map(|(id, craft)| {
            let def = level.vehicles().vehicle(craft.class)?;
            Some(Hull::of(id.0, def, &craft.body))
        })
        .collect();
    let people: Vec<(Vec3, Vec3)> = (world.query::<(&Player, Option<&Attached>)>().iter(world))
        .filter(|(_, on)| on.is_none_or(|on| !matches!(on.slot, AttachSlot::Seat(_))))
        .map(|(player, _)| standing_at(scale(player.0.origin, UNIT)))
        .collect();
    let mut objects = world.query::<&Object>();
    let states = level.states((objects.iter(world)).map(|object| (object.index, &object.state)));
    let rot = turned([called.yaw, 0.0, 0.0]);
    level.with(states.as_deref(), |collision| {
        TURNS_DEG.into_iter().find_map(|turn| {
            let (sin, cos) = sin_cos_deg(called.yaw + turn);
            let beside = add(called.at, [cos * away, sin * away, 0.0]);
            let ground = ground_at(collision, beside);
            let middle = [beside[0], beside[1], ground - low[2] + LIFT_M];
            let body = RigidState::at(CraftPos::from_metres(middle.map(f64::from))?, rot);
            let hull = Hull::of(called.id, vehicle, &body);
            let chest = add(called.at, [0.0, 0.0, CHEST_M]);
            let free = is_free(collision, &hull, chest, middle)
                && !hulls.iter().any(|other| other.touches(&hull))
                && !people.iter().any(|(low, high)| hull.is_in(*low, *high));
            free.then_some(body)
        })
    })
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
