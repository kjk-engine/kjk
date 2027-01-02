//! Vehicles that a player calls into the area with the console's `vehicle` and
//! `wingman` commands (`CheatOrder::Vehicle`), and other parts for a vehicle with the
//! `refit` command (`CheatOrder::Refit`). Vehicles that mods create ([`create`]) come in here
//! too.

use bevy_ecs::prelude::World;
use collision::{CollisionWorld, Contents, Extents, UNIT};
use sim_core::craft::{Camp, Exact, NewCraft, NewObject};
use sim_core::math::{Vec3, add, scale};
use sim_core::{CraftPos, DetQuat, InternId, Medium, PartInstanceId, SimId};
use sim_world::Id;
use sim_world::craft::{
    AttachSlot, Attached, CellPhysics, CraftBody, CraftPilot, CraftState, CraftSystems, RigidState,
    Seats, SpaceObject, Wing,
};
use space_api::records::LandingRecord;
use vehicle_api::records::UsedBy;
use vehicle_api::{Misfit, PartNames, VehicleCatalog, VehicleDef, heading_of, turned};

use super::cheats::Outcome;
use super::craft_around::{Hull, is_free};
use super::craft_seats::standing_at;
use super::{Clock, Level, NextId, Object, Player, RuleBookRes, Static, crafts};
use crate::action::Call;
use crate::combat::sheet::factions;
use crate::input::Seat;
use crate::kept::KeepsQueries as _;
use crate::math::sin_cos_deg;
use crate::notice::{Notice, Notices};
use crate::script::mods::{Refusal, refusals};

/// The directions in which a place is looked for, in degrees to the left of
/// where the player faces.
const TURNS_DEG: [f32; 8] = [0.0, 45.0, -45.0, 90.0, -90.0, 135.0, -135.0, 180.0];

/// How far above and below the player's soles the ground is looked for.
const GROUND_M: f32 = 4.0;

/// How far above the ground the hull is when the vehicle appears.
const LIFT_M: f32 = 0.15;

/// The same for a vehicle that nothing moves, which stays at this height.
const FIXED_LIFT_M: f32 = 0.02;

/// How high above the soles the way to the new vehicle has to be free.
const CHEST_M: f32 = 1.0;

/// The formation of the vehicles that come together.
pub(super) const FORMATION: &str = "kjk.vehicles:formation/arrowhead";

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

/// The faction of whoever flew a vehicle before. A vehicle that nobody flew is neutral.
pub(super) fn faction_or_neutral(faction: Option<u8>) -> u8 {
    faction.unwrap_or(factions::NEUTRAL)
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
    // Nobody can fly an object.
    let pilot = called.call.pilot.filter(|_| vehicle.object.is_none());
    craft.pilot = pilot.map(|pilot| CraftPilot {
        party: called.call.is_ally,
        wing,
        ..CraftPilot::new(pilot, factions::HOSTILE_1)
    });
    let mut em = world.spawn(Id(called.id));
    crafts::put(&mut em, Some(&craft));
}

/// Creates the vehicle that a mod asked for, and returns its number. It stands still.
///
/// Near a vehicle in space it appears at the place that the mod named, or a little above it when
/// another vehicle is there. On a planet, and near a character who stands on a landing pad in
/// space, it stands on the ground under or over that place. When there is no ground near, only a
/// vehicle that flies can appear there. The mod hears when the place is not free. A character on
/// foot would not see a ship that appears far above.
pub(super) fn create(world: &mut World, new: &NewCraft) -> Result<SimId, Refusal> {
    let level = world.resource::<Static>().0.clone();
    let medium = world.resource::<CellPhysics>().medium;
    let catalog = level.vehicles();
    let (vehicle, parts) = catalog.named(new.vehicle).ok_or(refusals::NAME)?;
    if (new.pilot).is_some_and(|(pilot, _)| catalog.pilot(pilot).is_none()) {
        return Err(refusals::NAME);
    }
    if vehicle.object.is_some() || !vehicle.is_fixed() && vehicle.tuning(medium) == InternId::NONE {
        return Err(refusals::VEHICLE);
    }
    if is_full(world, catalog) {
        return Err(refusals::FULL);
    }
    let is_in_space = world.resource::<CellPhysics>().is_open_space();
    let mut is_by_foot = false;
    let mut body = if let Some(exact) = new.exact {
        RigidState::at(exact.at, exact.turn)
    } else {
        let (mut from, is_on_foot) = near(world, new.near).ok_or(refusals::VEHICLE)?;
        is_by_foot = is_on_foot;
        if !is_in_space {
            from.rot = turned([heading_of(from.rot), 0.0, 0.0]);
        }
        let at_m = new.at_cm.map(|part| f64::from(part) / 100.0);
        let turn = turned([new.turn as f32 / 100.0, 0.0, 0.0]);
        let pos = from.pos.past(from.rot.turn(at_m)).ok_or(refusals::ROOM)?;
        RigidState::at(pos, from.rot.after(turn))
    };
    let place = if is_in_space && !is_by_foot {
        body = super::ship_fight::with_room(world, &level, vehicle, body);
        Place::InSpace
    } else {
        Place::OnGround
    };
    let body = clear(world, vehicle, body, (medium, place)).ok_or(refusals::ROOM)?;
    let id = number(world, new.exact)?;
    let mut craft = catalog.craft_with((vehicle, parts), body, medium, PartInstanceId::default);
    craft.pilot = new.pilot.map(|(pilot, camp)| hired(pilot, camp));
    let mut em = world.spawn(Id(id));
    crafts::put(&mut em, Some(&craft));
    Ok(id)
}

/// Whether the cell has as many vehicles as it can have at most.
fn is_full(world: &mut World, catalog: &VehicleCatalog) -> bool {
    let most = world.resource::<RuleBookRes>().0.vehicles.orders.crafts;
    let count = (world.kept::<&CraftBody>().iter(world))
        .filter_map(|craft| catalog.vehicle(craft.class))
        .filter(|vehicle| vehicle.object.is_none())
        .count();
    usize::try_from(most).is_ok_and(|most| count >= most)
}

/// Puts a vehicle into the world that the host had in this state, and returns its new number. It
/// flies on with the speed that it had, or it stands on the ground when there is ground near. Its
/// seats have to be free, and it has to be in open space or in an area by itself. So it cannot be
/// in a port, in tow or on a journey.
pub(super) fn restore(world: &mut World, mut state: CraftState) -> Result<SimId, Refusal> {
    let level = world.resource::<Static>().0.clone();
    let medium = world.resource::<CellPhysics>().medium;
    let catalog = level.vehicles();
    let craft = state.body.as_mut().ok_or(refusals::VEHICLE)?;
    let vehicle = catalog.vehicle(craft.class).ok_or(refusals::NAME)?;
    let tied = [
        state.attached.is_some(),
        state.missile.is_some(),
        state.travel.is_some(),
        state.tow.is_some(),
        vehicle.object.is_some(),
    ];
    if tied.contains(&true) {
        return Err(refusals::NOT_NOW);
    }
    let seats = state.seats.iter().flat_map(|seats| &seats.0);
    if { seats }.any(|seat| seat.occupant.is_some()) {
        return Err(refusals::SEAT);
    }
    if is_full(world, catalog) {
        return Err(refusals::FULL);
    }
    let body = craft.body;
    let place = Place::of(world);
    craft.body = clear(world, vehicle, body, (medium, place)).ok_or(refusals::ROOM)?;
    let id = number(world, None)?;
    crafts::put(&mut world.spawn(Id(id)), Some(&state));
    Ok(id)
}

/// Creates the object that a mod asked for, and returns its number. It appears at the place that
/// the mod named. A solid one appears a little above it when something else is there.
pub(super) fn create_object(world: &mut World, new: &NewObject) -> Result<SimId, Refusal> {
    let level = world.resource::<Static>().0.clone();
    let medium = world.resource::<CellPhysics>().medium;
    let catalog = level.vehicles();
    let object = (catalog.vehicle(new.object)).filter(|vehicle| vehicle.object.is_some());
    let object = object.ok_or(refusals::NAME)?;
    if !world.resource::<CellPhysics>().is_open_space() {
        return Err(refusals::NOT_NOW);
    }
    let most = world.resource::<RuleBookRes>().0.vehicles.orders.objects;
    let count = world.kept::<&SpaceObject>().iter(world).count();
    if usize::try_from(most).is_ok_and(|most| count >= most) {
        return Err(refusals::FULL);
    }
    let mut body = if let Some(exact) = new.exact {
        RigidState::at(exact.at, exact.turn)
    } else {
        let (from, _) = near(world, new.near).ok_or(refusals::VEHICLE)?;
        let at_m = new.at_cm.map(|part| f64::from(part) / 100.0);
        let pos = from.pos.past(from.rot.turn(at_m)).ok_or(refusals::ROOM)?;
        let turn = turned(new.turn.map(|part| part as f32 / 100.0));
        RigidState::at(pos, from.rot.after(turn))
    };
    if object.is_solid() {
        let body = &mut body;
        *body = super::ship_fight::with_room(world, &level, object, *body);
        let place = (medium, Place::InSpace);
        *body = clear(world, object, *body, place).ok_or(refusals::ROOM)?;
    }
    body.vel = new.vel_cm_s.map(|part| part as f32 / 100.0);
    let id = number(world, new.exact)?;
    let mut craft = catalog.new_craft(object, body, medium, PartInstanceId::default);
    if let (Some(stays_ms), Some(state)) = (new.stays_ms, &mut craft.object) {
        let now_ms = world.resource::<Clock>().time_ms;
        state.until_ms = now_ms.saturating_add(u64::from(stays_ms));
    }
    crafts::put(&mut world.spawn(Id(id)), Some(&craft));
    Ok(id)
}

/// The number of something new.
fn number(world: &mut World, exact: Option<Exact>) -> Result<SimId, Refusal> {
    let own = exact.map(|exact| exact.id);
    own.or_else(|| world.resource_mut::<NextId>().take())
        .ok_or(refusals::FULL)
}

/// The AI pilot with the record `pilot` that fights for `camp`.
pub(super) fn hired(pilot: InternId, camp: Camp) -> CraftPilot {
    let faction = match camp {
        Camp::Party => factions::PLAYER,
        Camp::Faction(faction) => faction,
    };
    CraftPilot {
        party: camp == Camp::Party,
        ..CraftPilot::new(pilot, faction)
    }
}

/// Where the craft or the character `id` is and where it looks, and whether it is a character on
/// foot. For a character that sits in a craft, it is the craft.
fn near(world: &mut World, id: SimId) -> Option<(RigidState, bool)> {
    let mut people = world.kept::<(&Id, &Player, Option<&Attached>)>();
    let person = people.iter(world).find(|(own, ..)| own.0 == id);
    let stands = person.map(|(_, player, on)| {
        let soles = [0.0, 0.0, crate::motion::SOLE_Z];
        let at = scale(add(player.0.origin, soles), UNIT);
        let on = on.filter(|on| !matches!(on.slot, AttachSlot::Remote(_)));
        (at, player.0.view[1], on.map(|on| on.parent))
    });
    let craft = match stands {
        Some((.., Some(parent))) => parent,
        _ => id,
    };
    let mut crafts = world.kept::<(&Id, &CraftBody)>();
    if let Some((_, craft)) = crafts.iter(world).find(|(own, _)| own.0 == craft) {
        return Some((craft.body, false));
    }
    let (at, yaw, _) = stands?;
    let pos = CraftPos::from_metres(at.map(f64::from))?;
    Some((RigidState::at(pos, turned([yaw, 0.0, 0.0])), true))
}

/// Whether a new vehicle looks for the ground.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Place {
    /// It is at exactly the place that was named.
    InSpace,
    /// It stands on the ground when there is ground near.
    OnGround,
}

impl Place {
    /// What is usual in this cell.
    fn of(world: &World) -> Self {
        if world.resource::<CellPhysics>().is_open_space() {
            Self::InSpace
        } else {
            Self::OnGround
        }
    }
}

/// `body` where the vehicle has room, on the ground if `place` says so. `None` when something is
/// in its way.
fn clear(
    world: &mut World,
    vehicle: &VehicleDef,
    body: RigidState,
    (medium, place): (Medium, Place),
) -> Option<RigidState> {
    let level = world.resource::<Static>().0.clone();
    let tuning = level.vehicles().tuning(vehicle.tuning(medium));
    let flies = vehicle.is_fixed() || tuning.is_some_and(|tuning| tuning.model.flies());
    let hulls = hulls(world, &level);
    let people = on_foot(world);
    let mut objects = world.kept::<&Object>();
    let states = level.states((objects.iter(world)).map(|object| (object.index, &object.state)));
    let above = height(vehicle);
    level.with(states.as_deref(), |collision| {
        let is_free = |body: RigidState| {
            let (hull, middle) = (Hull::of(SimId(0), vehicle, &body), body.pos.metres_f32());
            let free = is_free(collision, &hull, middle, middle)
                && !hulls.iter().any(|other| other.touches(&hull))
                && !people.iter().any(|(low, high)| hull.is_in(*low, *high));
            free.then_some(body)
        };
        if place == Place::InSpace {
            return is_free(body);
        }
        let at = body.pos.metres_f32();
        let Some(ground) = ground_near(collision, at) else {
            return flies.then(|| is_free(body))?;
        };
        let stands = |height: f32| {
            let middle = [at[0], at[1], height].map(f64::from);
            is_free(RigidState::at(CraftPos::from_metres(middle)?, body.rot))
        };
        // The ground under the ends of a large vehicle can be higher than under its middle.
        stands(ground + above).or_else(|| {
            let highest = clear_height(collision, vehicle, body.rot, [at[0], at[1], ground]);
            stands(sim_core::math::fmax(highest, ground + above))
        })
    })
}

/// The boxes of the characters who are in no seat, in metres.
fn on_foot(world: &mut World) -> Vec<(Vec3, Vec3)> {
    (world.kept::<(&Player, Option<&Attached>)>().iter(world))
        .filter(|(_, on)| on.is_none_or(|on| !matches!(on.slot, AttachSlot::Seat(_))))
        .map(|(player, _)| standing_at(scale(player.0.origin, UNIT)))
        .collect()
}

/// The craft that the character `who` sits in.
fn ship_of(world: &mut World, who: SimId) -> Option<SimId> {
    let mut crafts = world.kept::<(&Id, &CraftBody, &Seats)>();
    (crafts.iter(world))
        .find(|(.., seats)| seats.of(who).is_some())
        .map(|(id, ..)| id.0)
}

/// The place behind the last one that somebody has in the squad of `leader`.
pub(super) fn free_slot(world: &mut World, leader: SimId) -> u8 {
    let mut pilots = world.kept::<&CraftPilot>();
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
    let Some((vehicle, parts)) = catalog.outfit(asked.parts) else {
        return;
    };
    let mut crafts = world.kept::<(&CraftBody, &mut Seats, &mut CraftSystems)>();
    let own = (crafts.iter_mut(world))
        .find(|(craft, seats, _)| craft.class == vehicle.id && seats.of(asked.who).is_some());
    // The records were checked when the game read them, so the parts fit.
    let done = own.is_some_and(|(_, mut seats, mut systems)| {
        change_parts((catalog, vehicle), (&mut systems, Some(&mut seats)), parts).is_ok()
    });
    if !done {
        let told = (asked.seat, Notice::Cheat(Outcome::WrongVehicle));
        world.resource_mut::<Notices>().0.push(told);
    }
}

/// Changes the parts of a craft to `parts`. A seat that gets its first launcher locks from the
/// start, because until then its time in front of a target was that of its guns. The universe
/// gives the new parts their numbers after the tick.
pub(super) fn change_parts(
    (catalog, vehicle): (&VehicleCatalog, &VehicleDef),
    (systems, seats): (&mut CraftSystems, Option<&mut Seats>),
    parts: &PartNames,
) -> Result<(), Vec<Misfit>> {
    let seats = seats.map_or(&mut [][..], |seats| &mut seats.0[..]);
    let had: Vec<bool> = (0..seats.len())
        .map(|nth| catalog.has_launcher(vehicle, systems, nth))
        .collect();
    catalog.refit(vehicle, systems, parts, PartInstanceId::default)?;
    for (nth, seat) in seats.iter_mut().enumerate() {
        if !had[nth] && catalog.has_launcher(vehicle, systems, nth) {
            seat.lock_ms = 0;
        }
    }
    Ok(())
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
    let mut crafts = world.kept::<(&Id, &CraftBody)>();
    let leader = crafts.iter(world).find(|(id, _)| id.0 == wing.leader)?.1;
    let formation = level.vehicles().formation(wing.formation)?;
    let to = formation.place(wing.slot, &leader.body)?;
    let hulls = hulls(world, &level);
    let is_in_space = world.resource::<CellPhysics>().is_open_space();
    let mut objects = world.kept::<&Object>();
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
    let mut objects = world.kept::<&Object>();
    let states = level.states((objects.iter(world)).map(|object| (object.index, &object.state)));
    let rot = turned([landing.facing_deg, 0.0, 0.0]);
    let above = height(vehicle);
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

/// A new ship with the record `class` at the place `body`. Nobody flies it.
pub(crate) fn standing(world: &mut World, class: InternId, body: RigidState) -> Option<SimId> {
    let level = world.resource::<Static>().0.clone();
    let medium = world.resource::<CellPhysics>().medium;
    let vehicle = level.vehicles().vehicle(class)?;
    let id = number(world, None).ok()?;
    let craft = (level.vehicles()).new_craft(vehicle, body, medium, PartInstanceId::default);
    crafts::put(&mut world.spawn(Id(id)), Some(&craft));
    Some(id)
}

/// How a vehicle fits on a landing place of an area where no other vehicle is.
#[cfg(feature = "probes")]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LandingRoom {
    /// How far the ground under the middle of the vehicle is above the height that the record
    /// says, in metres. There is no number when no ground is near.
    pub ground_m: Option<f32>,
    /// Where the middle of the vehicle is when it has landed, in metres.
    pub middle: [f32; 3],
    /// How much higher the vehicle stands than on flat ground, in metres.
    pub raised_m: f32,
    /// How many parts of the hull have something solid between them and the middle of the vehicle.
    pub blocked: usize,
}

/// Looks how the vehicle `class` fits on the place `landing` of `level`.
#[cfg(feature = "probes")]
pub fn landing_room(
    level: &Level,
    class: InternId,
    landing: &LandingRecord,
) -> Option<LandingRoom> {
    let vehicle = level.vehicles().vehicle(class)?;
    let rot = turned([landing.facing_deg, 0.0, 0.0]);
    let above = height(vehicle);
    Some(level.with(None, |collision| {
        let lowest = landing.at[2] + above;
        let highest = clear_height(collision, vehicle, rot, landing.at);
        let height = sim_core::math::fmax(highest, lowest);
        let middle = [landing.at[0], landing.at[1], height];
        let is_blocked = |bumper: &&vehicle_api::Bumper| {
            let half = bumper.radius * 0.5;
            let extents = Extents {
                mins: [-half; 3],
                maxs: [half; 3],
            };
            let to = add(middle, rot.turn_f32(bumper.at));
            let hit = collision.trace(middle, to, &extents, Contents::PLAYER_SOLID);
            hit.start_solid || hit.fraction < 1.0
        };
        LandingRoom {
            ground_m: ground_near(collision, landing.at).map(|ground| ground - landing.at[2]),
            middle,
            raised_m: height - lowest,
            blocked: vehicle.bumpers.iter().filter(is_blocked).count(),
        }
    }))
}

/// How high the middle of the vehicle is over the ground when it appears. Wheels and legs reach
/// further down than the hull.
fn height(vehicle: &VehicleDef) -> f32 {
    let lift = if vehicle.is_fixed() {
        FIXED_LIFT_M
    } else {
        LIFT_M
    };
    sim_core::math::fmax(lift - vehicle.bounds.0[2], vehicle.rest_height)
}

/// The hulls of all vehicles.
pub(super) fn hulls<'l>(world: &mut World, level: &'l Level) -> Vec<Hull<'l>> {
    (world.kept::<(&Id, &CraftBody)>().iter(world))
        .filter_map(|(id, craft)| {
            let def = level.vehicles().vehicle(craft.class)?;
            Some(Hull::of(id.0, def, &craft.body))
        })
        .collect()
}

/// How far the hull of a vehicle reaches from its middle to the sides, in metres.
fn half_width(vehicle: &VehicleDef) -> f32 {
    let (low, high) = vehicle.bounds;
    let reach = |axis: usize| sim_core::math::fmax(-low[axis], high[axis]);
    (reach(0) * reach(0) + reach(1) * reach(1)).sqrt()
}

/// The middle of the vehicle that the player's character sits in, at the height of the character,
/// and the half width of this vehicle.
fn own_vehicle(world: &mut World, level: &Level, called: &Called) -> Option<(Vec3, f32)> {
    let own = ship_of(world, called.who)?;
    let mut crafts = world.kept::<(&Id, &CraftBody)>();
    let craft = crafts.iter(world).find(|(id, _)| id.0 == own)?.1;
    let [x, y, _] = craft.body.pos.metres_f32();
    let def = level.vehicles().vehicle(craft.class)?;
    Some(([x, y, called.at[2]], half_width(def)))
}

/// Where the vehicle has room. It is looked for around the character first. A small vehicle or
/// object there can be inside of the hull of the ship that the character sits in, so the places
/// around this ship come next.
///
/// An object that ships set off when they come close, such as a mine, appears farther away than that
/// from the ship that the character sits in. It would be gone at once otherwise.
fn place(world: &mut World, called: &Called, vehicle: &VehicleDef) -> Option<RigidState> {
    let level = world.resource::<Static>().0.clone();
    let gap = world.resource::<RuleBookRes>().0.vehicles.console.gap_m;
    let own = own_vehicle(world, &level, called);
    let object = vehicle.object.as_ref();
    let goes_off = object.filter(|object| own.is_some() && object.used_by == UsedBy::Near);
    let clear_m = goes_off.map_or(0.0, |object| object.use_m);
    let from = std::iter::once((called.at, 0.0));
    let from = from.filter(|_| goes_off.is_none()).chain(own);
    let hulls = hulls(world, &level);
    let people = on_foot(world);
    let mut objects = world.kept::<&Object>();
    let states = level.states((objects.iter(world)).map(|object| (object.index, &object.state)));
    let rot = turned([called.yaw, 0.0, 0.0]);
    let above = height(vehicle);
    level.with(states.as_deref(), |collision| {
        let mut ways = from.flat_map(|from| TURNS_DEG.map(|turn| (from, turn)));
        ways.find_map(|((at, wide), turn)| {
            let away = wide + clear_m + half_width(vehicle) + gap;
            let (sin, cos) = sin_cos_deg(called.yaw + turn);
            let beside = add(at, [cos * away, sin * away, 0.0]);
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
    ground_near(world, at).unwrap_or(at[2])
}

/// How high the ground is near the height of `at`, if there is any.
fn ground_near(world: &dyn CollisionWorld, at: Vec3) -> Option<f32> {
    let from = add(at, [0.0, 0.0, GROUND_M]);
    let to = add(at, [0.0, 0.0, -GROUND_M]);
    let hit = world.trace(from, to, &Extents::POINT, Contents::PLAYER_SOLID);
    (hit.fraction < 1.0 && !hit.start_solid).then_some(hit.end[2])
}
