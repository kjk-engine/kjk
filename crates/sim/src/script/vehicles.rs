//! The routines of `kjk_vehicles` (`script_ncs::kjk`), with which a script of KOTOR reads the
//! vehicles and gives them orders.
//!
//! A routine that reads sees the vehicles as they are when the scripts of the step begin. A
//! routine that changes something makes a [`CraftRequest`]. It is carried out with the requests of
//! the mods at the end of the step (`world::mod_campaign::settle`), and the log of the scripts
//! says when it is refused.

use script_ncs::catalog::Routine;
use script_ncs::vm::{ObjectId, Value};
use sim_core::craft::{
    Camp, ContactFacts, CraftFacts, CraftRequest, Crafts, Exact, Journey, MOST_NEW_CRAFTS,
    MOST_NEW_OBJECTS, NewCraft, NewObject, PartFacts, PilotOrder, SeatFacts, ShipFacts, Stat,
    craft_state, order, part_state, seat_state,
};
use sim_core::hooks::NO_ID;
use sim_core::screens::{ScreenRequest, screen_parts};
use sim_core::{CraftPos, InternId, SimId};

use crate::input::Seat;

use super::Change;
use super::actions::Action;

use super::engine::{Engine, float, int, maybe, object, seconds_ms, string, text, truth, walk};

/// The number of the party among the factions (`VEHICLE_FACTION_PARTY`).
const PARTY: i32 = -1;
/// What `GetVehicleFaction` gives when nobody is in the vehicle (`VEHICLE_FACTION_NONE`).
const NOBODY: i32 = -2;

/// How a character gets into a vehicle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WayIn<'a> {
    /// It is close enough to sit down.
    pub is_near: bool,
    /// Where it goes otherwise, in metres on the ground.
    pub at: [f32; 3],
    /// The script that decides whether it can get in.
    pub check: Option<&'a str>,
}

/// Somebody wants to sit down in a seat with a check. The script of the check says in the same
/// tick whether it lets the character in.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SeatAsk {
    pub who: SimId,
    pub craft: SimId,
    /// The number of the seat.
    pub nth: u8,
    /// The script.
    pub check: String,
    /// The player who hears when nobody gets in: the one who plays the character, or the one who
    /// sent it there.
    pub player: Option<Seat>,
    /// The seat is in another cell than the character, so the universe brings the character there
    /// (`universe_aboard`).
    pub crosses: bool,
    pub lets_in: bool,
}

/// The vehicles of a cell as its scripts see them. A script in a ship sees that ship too.
pub trait Vehicles: Crafts {
    /// Whether `script` runs when a vehicle is not there any more. It then runs although nobody
    /// can ask the vehicle anything.
    fn is_last_script(&self, script: &str) -> bool;
    /// Where the middle of a vehicle of this cell is, in metres, and where its nose points, in
    /// degrees.
    fn place(&self, craft: SimId) -> Option<([f32; 3], f32)>;
    /// The vehicle in which the character `who` sits, and the name of the seat.
    fn seat_of(&self, who: SimId) -> Option<(SimId, String)>;
    /// The ship in whose inside this cell is.
    fn own_ship(&self) -> Option<SimId>;
    /// Where somebody at `at`, in metres, is in the galaxy. `None` in a game without star systems.
    fn around(&self, at: [f32; 3]) -> Option<ShipFacts>;
    /// How a character at `from`, in metres, gets into the seat `seat` of `craft`. With
    /// [`InternId::NONE`] it is the first free one. `None` when nobody can get in there.
    fn way_in(&self, craft: SimId, seat: InternId, from: [f32; 3]) -> Option<WayIn<'_>>;
}

/// A cell without vehicles.
pub struct NoVehicles;

impl Crafts for NoVehicles {
    fn list(&self, _: u32, _: usize) -> Vec<SimId> {
        Vec::new()
    }

    fn craft(&self, _: SimId) -> Option<CraftFacts> {
        None
    }

    fn cargo(&self, _: SimId) -> Option<u32> {
        None
    }

    fn parts(&self, _: SimId) -> &[PartFacts] {
        &[]
    }

    fn seats(&self, _: SimId) -> &[SeatFacts] {
        &[]
    }

    fn contacts(&self, _: SimId) -> &[ContactFacts] {
        &[]
    }

    fn ship(&self, _: SimId) -> Option<ShipFacts> {
        None
    }

    fn name(&self, _: u64) -> Option<String> {
        None
    }
}

impl Vehicles for NoVehicles {
    fn is_last_script(&self, _: &str) -> bool {
        false
    }

    fn place(&self, _: SimId) -> Option<([f32; 3], f32)> {
        None
    }

    fn seat_of(&self, _: SimId) -> Option<(SimId, String)> {
        None
    }

    fn own_ship(&self) -> Option<SimId> {
        None
    }

    fn around(&self, _: [f32; 3]) -> Option<ShipFacts> {
        None
    }

    fn way_in(&self, _: SimId, _: InternId, _: [f32; 3]) -> Option<WayIn<'_>> {
        None
    }
}

/// Whether a routine with this name is one of `kjk_vehicles`.
pub(super) fn handles(name: &str) -> bool {
    script_ncs::kjk::catalog().routine_named(name).is_some()
}

/// The number of a record, a hardpoint or a seat. An empty name is none.
fn id(name: &str) -> InternId {
    match name {
        "" => InternId::NONE,
        name => InternId::of(name),
    }
}

/// `routine` called by `caller` with `args`: its value. `None` for a routine that is not here.
pub(super) fn call(
    engine: &mut Engine,
    routine: &Routine,
    caller: ObjectId,
    args: &[Value],
) -> Option<Value> {
    let name = &*routine.name;
    if let Some(value) = read(engine, name, caller, args) {
        return Some(value);
    }
    let made = match name {
        "CreateVehicle" => Some(new_craft(engine, caller, args)),
        "CreateSpaceObject" => Some(new_object(engine, caller, args)),
        _ => None,
    };
    if let Some(made) = made {
        let made = made.and_then(|request| {
            let id = request.exact();
            ask(engine, request).map(|()| id)
        });
        return Some(maybe(match made {
            Ok(id) => id.map(|id| ObjectId(id.0)),
            Err(why) => {
                engine.trace(&format!("{name}: {why}"));
                None
            }
        }));
    }
    let done = screen(name, engine, args).or_else(|| change(name, engine, caller, args))?;
    if let Err(why) = done {
        engine.trace(&format!("{name}: {why}"));
    }
    Some(Value::Int(0))
}

/// The routines for the screens of mods.
fn screen(name: &str, engine: &mut Engine, args: &[Value]) -> Option<Result<(), String>> {
    let who = SimId(object(args, 0).0);
    let request = match name {
        "OpenModScreen" => {
            let screen = text(args, 1);
            if screen_parts(screen).is_none() {
                return Some(Err(format!(
                    "{screen:?} is no name of a screen, such as \"my-mod:market\""
                )));
            }
            let about = Some(SimId(object(args, 2).0)).filter(|about| about.0 != NO_ID);
            ScreenRequest::Open {
                who,
                screen: screen.to_string(),
                about,
            }
        }
        "CloseModScreen" => ScreenRequest::Close { who },
        _ => return None,
    };
    engine.out.screens.push(request);
    Some(Ok(()))
}

/// The routines that only read.
fn read(engine: &mut Engine, name: &str, caller: ObjectId, args: &[Value]) -> Option<Value> {
    let vehicles = engine.view.vehicles;
    let craft = SimId(object(args, 0).0);
    let facts = || vehicles.craft(craft);
    let number = |of: fn(&CraftFacts) -> i32| Value::Int(facts().as_ref().map_or(0, of));
    let is = |bit: u32| truth(facts().is_some_and(|facts| facts.state & bit != 0));
    let named = |id: u64| string(vehicles.name(id).unwrap_or_else(String::new));
    let thing = |id: u32| maybe((id != NO_ID).then_some(ObjectId(id)));
    let part = || {
        let hardpoint = id(text(args, 1)).0;
        let mut parts = vehicles.parts(craft).iter();
        parts.find(|part| part.hardpoint == hardpoint)
    };
    Some(match name {
        "GetVehicle" => maybe(vehicle_of(engine, object(args, 0))),
        "GetIsVehicle" => truth(facts().is_some()),
        "GetIsSpaceObject" => is(craft_state::OBJECT),
        "GetFirstVehicle" => {
            let all = vehicles.list(0, usize::MAX);
            let all = all.into_iter().map(|craft| ObjectId(craft.0)).collect();
            engine.first(caller, walk::VEHICLES, all)
        }
        "GetNextVehicle" => engine.next(caller, walk::VEHICLES),
        "GetVehicleRecord" => named(facts().map_or(0, |facts| facts.vehicle)),
        "GetVehicleHull" => number(|facts| facts.hull),
        "GetMaxVehicleHull" => number(|facts| facts.hull_most),
        "GetVehicleShield" => {
            let facts = facts();
            let side = usize::try_from(int(args, 1)).ok();
            let points = facts.and_then(|facts| facts.shield.get(side?).copied());
            Value::Int(points.unwrap_or(0))
        }
        "GetMaxVehicleShield" => number(|facts| facts.shield_most),
        "GetVehicleSpeed" => {
            let vel = facts().map_or([0.0; 3], |facts| facts.vel);
            Value::Float(crate::math::length(vel))
        }
        "GetVehicleCargo" => {
            let kg = vehicles.cargo(craft).unwrap_or(0);
            Value::Int(i32::try_from(kg).unwrap_or(i32::MAX))
        }
        "GetIsVehicleDisabled" => is(craft_state::OUT),
        "GetIsVehicleOnGround" => is(craft_state::GROUNDED),
        "GetIsVehicleDocked" => is(craft_state::DOCKED),
        "GetIsVehicleParty" => is(craft_state::PARTY),
        "GetVehicleFaction" => Value::Int(match facts() {
            Some(facts) if facts.state & craft_state::PARTY != 0 => PARTY,
            Some(facts) => i32::try_from(facts.faction).unwrap_or(NOBODY),
            None => NOBODY,
        }),
        "GetVehicleDriver" => thing(facts().map_or(NO_ID, |facts| facts.pilot)),
        "GetVehicleTarget" => thing(facts().map_or(NO_ID, |facts| facts.target)),
        "GetVehicleSeat" => {
            let seat = vehicles.seat_of(craft).map(|(_, seat)| seat);
            string(seat.unwrap_or_else(String::new))
        }
        "GetVehicleOccupant" => {
            let seat = id(text(args, 1)).0;
            let mut seats = vehicles.seats(craft).iter();
            let seat = seats.find(|own| own.seat == seat);
            thing(seat.map_or(NO_ID, |seat| seat.occupant))
        }
        "GetCrewSkill" => {
            let seat = id(text(args, 1)).0;
            let mut seats = vehicles.seats(craft).iter();
            let seat = seats.find(|own| own.seat == seat);
            let crew = seat.filter(|seat| seat.state & seat_state::CREW != 0);
            Value::Int(crew.map_or(-1, |seat| seat.crew_skill as i32))
        }
        "GetIsVehicleSeatLocked" => {
            let seat = id(text(args, 1)).0;
            let mut seats = vehicles.seats(craft).iter();
            let seat = seats.find(|own| own.seat == seat);
            truth(seat.is_some_and(|seat| seat.state & seat_state::LOCKED != 0))
        }
        "GetVehiclePart" => named(part().map_or(0, |part| part.part)),
        "GetVehiclePartIntegrity" => {
            let integrity = part().map_or(0, |part| part.integrity);
            Value::Int(i32::try_from(integrity).unwrap_or(0))
        }
        "GetIsVehiclePartWorking" => {
            truth(part().is_some_and(|part| part.state & part_state::WORKS != 0))
        }
        "GetVehicleContact" => {
            let other = object(args, 1).0;
            let mut contacts = vehicles.contacts(craft).iter();
            let known = contacts.find(|contact| contact.craft == other);
            Value::Int(known.map_or(0, |contact| contact.level as i32))
        }
        "GetCurrentSystem" => named(ship(engine, args).map_or(0, |ship| ship.system)),
        "GetCurrentPlace" => named(ship(engine, args).map_or(0, |ship| ship.near)),
        "GetShipJourney" => {
            let ship = vehicles.ship(craft);
            Value::Int(ship.map_or(0, |ship| ship.journey as i32))
        }
        "GetShipJourneyGoal" => named(vehicles.ship(craft).map_or(0, |ship| ship.goal)),
        _ => return None,
    })
}

/// The vehicle in which `who` sits, or the ship in whose inside it is.
fn vehicle_of(engine: &Engine, who: ObjectId) -> Option<ObjectId> {
    let vehicles = engine.view.vehicles;
    let sits = vehicles.seat_of(SimId(who.0)).map(|(craft, _)| craft);
    let is_inside = || engine.view.thing(who).and(vehicles.own_ship());
    sits.or_else(is_inside).map(|craft| ObjectId(craft.0))
}

/// Where the ship or the character that the first argument names is in the galaxy.
fn ship(engine: &Engine, args: &[Value]) -> Option<ShipFacts> {
    let (vehicles, what) = (engine.view.vehicles, object(args, 0));
    let what = vehicle_of(engine, what).unwrap_or(what);
    let craft = vehicles.ship(SimId(what.0));
    craft.or_else(|| vehicles.around(engine.position(what)?))
}

/// The routines that change something. `None` for a routine that is not here.
fn change(
    name: &str,
    engine: &mut Engine,
    caller: ObjectId,
    args: &[Value],
) -> Option<Result<(), String>> {
    let craft = SimId(object(args, 0).0);
    let hardpoint = id(text(args, 1));
    let travel = |journey: Journey| Ok(CraftRequest::Travel { craft, journey });
    let to = || match id(text(args, 1)) {
        InternId::NONE => Err("it needs the name of a place".to_string()),
        place => Ok(place),
    };
    let request = match name {
        "RemoveVehicle" => Ok(CraftRequest::Remove { craft }),
        "ChangeVehicleHull" => Ok(CraftRequest::Hull {
            craft,
            points: int(args, 1),
        }),
        "SetVehiclePartIntegrity" => Ok(CraftRequest::Part {
            craft,
            hardpoint,
            integrity: int(args, 2).clamp(0, 1_000) as u32,
        }),
        "SetVehiclePartOn" => Ok(CraftRequest::Switch {
            craft,
            hardpoint,
            is_on: int(args, 2) != 0,
        }),
        "SetVehiclePart" => Ok(CraftRequest::Refit {
            craft,
            hardpoint,
            part: id(text(args, 2)),
        }),
        "ChangeVehicleStat" => {
            let stat = text(args, 1);
            let stat = Stat::named(stat).ok_or_else(|| format!("there is no number {stat:?}"));
            stat.map(|stat| CraftRequest::Tune {
                craft,
                key: int(args, 4) as u32,
                stat,
                by: int(args, 2),
                for_ms: seconds_ms(float(args, 3)),
            })
        }
        "SetVehiclePilot" => camp(int(args, 2)).map(|camp| CraftRequest::Pilot {
            craft,
            pilot: id(text(args, 1)),
            camp,
        }),
        "SetPilotOrder" => {
            let target = object(args, 2);
            let target = (target != ObjectId::INVALID).then_some(SimId(target.0));
            command(int(args, 1), target, None).map(|order| CraftRequest::Order { craft, order })
        }
        "SetPilotOrderAtLocation" => {
            let number = int(args, 1);
            let has_place = [order::HOLD, order::GO, order::THEN].map(|order| order as i32);
            let place = engine.place(args, 2).map(|(at, _)| at);
            match place {
                _ if !has_place.contains(&number) => {
                    Err(format!("the order {number} has no place"))
                }
                None => Err("there is no such location".to_string()),
                at => command(number, None, at).map(|order| CraftRequest::Order { craft, order }),
            }
        }
        "EnterVehicleSeat" => Ok(CraftRequest::Seat {
            craft,
            who: SimId(object(args, 2).0),
            seat: id(text(args, 1)),
        }),
        "LeaveVehicle" => Ok(CraftRequest::Unseat { who: craft }),
        "ActionEnterSeat" => {
            let action = Action::EnterSeat {
                vehicle: object(args, 0),
                seat: id(text(args, 1)),
                run: int(args, 2) != 0,
            };
            engine.queue(caller, action);
            return Some(Ok(()));
        }
        "ActionLeaveVehicle" => {
            engine.queue(caller, Action::LeaveSeat);
            return Some(Ok(()));
        }
        "SetCrewSkill" => CraftRequest::crew_skill(craft, hardpoint, i64::from(int(args, 2))),
        "SetVehicleGunner" => Ok(CraftRequest::Gunner {
            craft,
            seat: hardpoint,
            gunner: match text(args, 2) {
                "" => InternId::NONE,
                name => id(name),
            },
        }),
        "SetVehicleSeatLocked" => Ok(CraftRequest::SeatLock {
            craft,
            seat: hardpoint,
            shut: int(args, 2) != 0,
        }),
        "SetVehicleCargo" => CraftRequest::cargo(craft, i64::from(int(args, 1))),
        "RequestDock" => Ok(CraftRequest::Dock { craft }),
        "RequestUndock" => Ok(CraftRequest::Undock { craft }),
        "JumpToSystem" => to().and_then(|place| travel(Journey::Jump(place))),
        "CruiseToPlace" => travel(Journey::Cruise(to().ok())),
        "LandShip" => to().and_then(|place| travel(Journey::Land(place))),
        "LaunchShip" => travel(Journey::Launch),
        "StopShipJourney" => travel(Journey::Stop),
        _ => return None,
    };
    Some(request.and_then(|request| ask(engine, request)))
}

/// Asks for a change at the end of the step.
fn ask(engine: &mut Engine, request: CraftRequest) -> Result<(), String> {
    request.check()?;
    engine.out.changes.push(Change::Craft(request));
    Ok(())
}

/// The order with this number.
fn command(number: i32, target: Option<SimId>, at: Option<[f32; 3]>) -> Result<PilotOrder, String> {
    let order = u32::try_from(number).map_err(|_| format!("there is no order {number}"))?;
    PilotOrder::of(order, target, at)
}

/// For whom an AI pilot fights.
fn camp(faction: i32) -> Result<Camp, String> {
    match faction {
        PARTY => Ok(Camp::Party),
        row => {
            (u8::try_from(row).map(Camp::Faction)).map_err(|_| format!("there is no faction {row}"))
        }
    }
}

/// The number and the place of something new, at the location that is the second argument.
fn exact(engine: &mut Engine, args: &[Value]) -> Result<Exact, String> {
    let (at, yaw) = engine.place(args, 1).ok_or("there is no such location")?;
    let at = CraftPos::from_metres(at.map(f64::from)).ok_or("the location is too far away")?;
    let id = engine.out.number().ok_or("the game has no more numbers")?;
    Ok(Exact {
        id: SimId(id.0),
        at,
        turn: vehicle_api::turned([yaw, 0.0, 0.0]),
    })
}

/// How many vehicles or objects the scripts of this step asked for.
fn asked_for(engine: &Engine, is_one: fn(&CraftRequest) -> bool) -> usize {
    let changes = engine.out.changes.iter();
    changes
        .filter(|change| matches!(change, Change::Craft(request) if is_one(request)))
        .count()
}

/// `CreateVehicle`.
fn new_craft(
    engine: &mut Engine,
    caller: ObjectId,
    args: &[Value],
) -> Result<CraftRequest, String> {
    if asked_for(engine, |request| matches!(request, CraftRequest::Create(_))) >= MOST_NEW_CRAFTS {
        return Err(format!(
            "scripts can create {MOST_NEW_CRAFTS} vehicles in one step"
        ));
    }
    let camp = camp(int(args, 3))?;
    let pilot = id(text(args, 2));
    Ok(CraftRequest::Create(NewCraft {
        vehicle: id(text(args, 0)),
        pilot: (pilot != InternId::NONE).then_some((pilot, camp)),
        near: SimId(caller.0),
        key: 0,
        turn: 0,
        at_cm: [0; 3],
        exact: Some(exact(engine, args)?),
    }))
}

/// `CreateSpaceObject`.
fn new_object(
    engine: &mut Engine,
    caller: ObjectId,
    args: &[Value],
) -> Result<CraftRequest, String> {
    let is_one = |request: &CraftRequest| matches!(request, CraftRequest::CreateObject(_));
    if asked_for(engine, is_one) >= MOST_NEW_OBJECTS {
        return Err(format!(
            "scripts can create {MOST_NEW_OBJECTS} objects in one step"
        ));
    }
    let stays_ms = seconds_ms(float(args, 2));
    Ok(CraftRequest::CreateObject(NewObject {
        object: id(text(args, 0)),
        near: SimId(caller.0),
        key: 0,
        at_cm: [0; 3],
        vel_cm_s: [0; 3],
        turn: [0; 3],
        stays_ms: (stays_ms != 0).then_some(stays_ms),
        exact: Some(exact(engine, args)?),
    }))
}
