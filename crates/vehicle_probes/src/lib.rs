//! Checks of the vehicles and the star systems that come with kjk. A real
//! character gets into a vehicle in a real `Universe` and drives or flies it.

pub mod air;
pub mod alone;
pub mod baked;
pub mod battle;
pub mod boarding;
pub mod captures;
pub mod charts;
pub mod choices;
pub mod components;
pub mod crew;
pub mod crew_orders;
#[cfg(feature = "mods")]
mod crowd;
#[cfg(feature = "mods")]
mod customs;
pub mod decks;
pub mod detail;
#[cfg(feature = "mods")]
mod display;
mod dock_pairs;
pub mod docks;
pub mod duels;
pub mod dunes;
pub mod editor;
pub mod emplacements;
pub mod encounters;
pub mod engine_parts;
pub mod faints;
pub mod fair;
pub mod far_ships;
pub mod forced;
mod forces;
mod game_ports;
#[cfg(feature = "mods")]
mod garage;
mod getting_in;
pub mod groups;
pub mod guests;
#[cfg(feature = "mods")]
pub mod guide;
pub mod guns;
pub mod handoffs;
pub mod hatches;
pub mod hawk;
pub mod helm;
pub mod hooks;
pub mod journeys;
#[cfg(feature = "mods")]
mod keys;
pub mod landing;
pub mod large_battles;
pub mod liars;
pub mod limits;
pub mod locks;
pub mod matchups;
pub mod members;
pub mod missiles;
#[cfg(feature = "mods")]
pub mod mods;
pub mod mounts;
pub mod network;
pub mod newcomers;
pub mod news;
pub mod objects;
pub mod on_foot;
mod openings;
pub mod orders;
pub mod parallel;
pub mod parts;
mod passages;
pub mod pilots;
pub mod places;
pub mod plans;
pub mod pods;
pub mod port_crews;
pub mod ports;
#[cfg(feature = "mods")]
pub mod projects;
pub mod providers;
pub mod purses;
pub mod raid;
pub mod ramps;
pub mod regions;
pub mod repairs;
pub mod rolling;
pub mod rooms;
pub mod run_over;
#[cfg(feature = "mods")]
mod salvage;
pub mod scripts;
pub mod sensors;
pub mod servers;
pub mod shields;
pub mod ship_areas;
pub mod squadron;
pub mod squads;
pub mod storage;
pub mod story_ships;
pub mod systems;
pub mod targets;
pub mod tows;
pub mod traffic;
pub mod travel;
pub mod travellers;
pub mod turrets;
pub mod unknown_ships;
pub mod voyage;

use std::sync::Arc;
use vehicle_fixtures::{
    BIKE, CELL, COURIER, PLAYER, TICKS_A_SECOND, WALL_M, ahead, checked, empty_module, ground,
    holding, length, level_on, soles, vehicles, with_files,
};
pub use vehicle_fixtures::{Drive, TICK_MS, of_both_games, with_a_mod};

use collision::{BoxWorld, Solid, UNIT};
use record::parse_record_toml;
use sim::action::{Action, HelmOrder};
use sim::cheats::Outcome;
use sim::combat::Sheath;
use sim::motion::{Anim, AnimTable};
use sim::probe::{Checks, check};
use sim::{
    Command, Level, LevelCraft, Seat, SimWorld, Snapshot, StepReason, TickInput, Universe,
    UniverseHead, UniverseLoadPolicy, WorldConfig, buttons,
};
use sim_core::quat::dot;
use sim_core::universe::CellFrame;
use sim_core::{CellId, CraftPos, DetQuat, InternId, Medium, PartInstanceId, SimId};
use sim_world::craft::{CraftBody, RigidState, vehicle_buttons};
use sim_world::input::VehicleAxes;
use sim_world::notice::Notice;
use vehicle_api::{Stop, Trial, VehicleCatalog, trial};

/// Gives the checks the vehicles that come with kjk. A program calls this before its first check.
pub fn begin() {
    vehicle_fixtures::provide(vehicle_fixtures::Builtin {
        records: vehicle_builtin::records,
        models: vehicle_builtin::models,
    });
}

/// A mod that puts a part into the bike of kjk. It also has a ship that cannot
/// fly in air.
const BOOSTED: &str = r#"
schema = 1

[[records]]
record = "probe.boost:part/booster"
[records.fields]
name = "Booster"
kind = "booster"

[[records]]
record = "kjk.vehicles:vehicle/speeder_bike"
[records.fields.loadout]
booster = "probe.boost:part/booster"

[[records]]
record = "probe.boost:vehicle/tug"
[records.fields]
name = "Tug"
mass_kg = 5000
hull = [{ at = [0.0, 0.0, 0.0], half = [2.0, 1.0, 1.0] }]
tuning = { vacuum = "kjk.vehicles:handling/courier_space" }
[records.fields.seats.pilot]
kind = "pilot"
at = [1.0, 0.0, 0.0]
channels = ["flight"]
"#;

fn turning(command: Command, rates: [f32; 3]) -> Command {
    Command {
        vehicle_axes: VehicleAxes::new(rates),
        ..command
    }
}

/// Where the nose points, in degrees to the left of the X axis.
fn heading(body: &RigidState) -> f32 {
    let nose = body.rot.turn_f32([1.0, 0.0, 0.0]);
    nose[1].atan2(nose[0]).to_degrees()
}

fn enters() -> Result<String, String> {
    let mut drive = Drive::bike()?;
    // The player holds the key that chose the seat for a while.
    let held = Command {
        buttons: buttons::USE,
        ..Command::default()
    };
    let vehicle = drive.craft;
    drive.step(held, Some(Action::EnterSeat { vehicle, seat: 0 }));
    drive.seated(0)?;
    drive.run(held, 0.5);
    let stays = drive.seat()?;
    let (body, sits) = (drive.body()?.body, drive.character()?);
    let seat = body.point([-0.75, 0.0, 0.2]).map(|metres| metres as f32);
    let at = sits.origin.map(|units| units * UNIT);
    let off = length(std::array::from_fn(|axis| at[axis] - seat[axis]));
    check(
        off < 0.001 && stays == Some(0),
        format!("in seat {stays:?}, {:.2} mm from its place", 1_000.0 * off),
    )
}

/// A character that runs to the bike and sits down does not run on in the seat.
fn sits_still() -> Result<String, String> {
    let mut drive = Drive::bike()?;
    drive.run(ahead(1.0), 0.25);
    let ran = drive.character()?.legs.anim;
    drive.enter(0);
    drive.seated(0)?;
    drive.run(ahead(1.0), 1.0);
    let (sits, player) = (drive.character()?.legs.anim, drive.player);
    let snapshot = drive.snapshot()?;
    let fighter = (snapshot.entities.iter())
        .find(|entity| entity.id == player)
        .and_then(|entity| entity.fighter.as_ref())
        .ok_or("the player has no fighter")?;
    check(
        ran != sits
            && sits == Anim::BOTH_STAND1
            && fighter.sheath == Sheath::Holstered
            && !fighter.saber.on,
        format!(
            "the legs went from {} to {}, and the weapon is {:?}",
            ran.name(),
            sits.name(),
            fighter.sheath
        ),
    )
}

fn too_far() -> Result<String, String> {
    let mut drive = Drive::new(BIKE, [0.0, 12.0, 0.9], false)?;
    drive.enter(0);
    let (seat, told) = (drive.seat()?, drive.notices());
    check(
        seat.is_none() && told.contains(&Notice::OutOfReach),
        format!("12 m away, the player is in {seat:?} and was told {told:?}"),
    )
}

fn changes() -> Result<String, String> {
    let mut drive = Drive::riding()?;
    drive.run(ahead(1.0), 2.0);
    let fast = length(drive.body()?.body.vel);
    drive.enter(1);
    drive.seated(1)?;
    drive.run(ahead(1.0), 6.0);
    let slow = length(drive.body()?.body.vel);
    drive.seated(1)?;
    check(
        fast > 20.0 && slow < 1.0,
        format!("{fast:.1} m/s with a pilot, {slow:.1} m/s after the pilot took the other seat"),
    )
}

fn leaves() -> Result<String, String> {
    let mut drive = Drive::riding()?;
    drive.run(Command::default(), 1.0);
    let press = Command {
        buttons: buttons::USE,
        ..Command::default()
    };
    drive.step(press, None);
    drive.finishes();
    drive.step(Command::default(), None);
    let seat = drive.seat()?;
    drive.run(Command::default(), 1.0);
    let (body, state) = (drive.body()?.body, drive.character()?);
    let (at, bike) = (soles(&state), body.pos.metres_f32());
    let side = (at[1] - bike[1]).abs();
    check(
        seat.is_none() && state.ground.is_some() && at[2].abs() < 0.02 && (side - 1.2).abs() < 0.05,
        format!(
            "in {seat:?}, {side:.2} m beside the bike, soles at {:.3} m",
            at[2]
        ),
    )
}

fn leaves_while_driving() -> Result<String, String> {
    let mut drive = Drive::riding()?;
    drive.run(ahead(0.3), 2.0);
    let speed = length(drive.body()?.body.vel);
    let press = Command {
        buttons: buttons::USE,
        ..Command::default()
    };
    drive.step(press, None);
    let (seat, state) = (drive.seat()?, drive.character()?);
    let kept = length(state.velocity) * UNIT;
    drive.run(Command::default(), 6.0);
    let after = length(drive.body()?.body.vel);
    check(
        seat.is_none() && (kept - speed).abs() < 2.0 && speed > 10.0 && after < 0.5,
        format!(
            "the bike went {speed:.1} m/s, the character {kept:.1} m/s after the jump, and the empty bike {after:.2} m/s six seconds later"
        ),
    )
}

fn bumps_into_hull() -> Result<String, String> {
    // The rear of the bike is 2.6 m ahead of the character.
    let mut drive = Drive::new(BIKE, [6.0, 0.0, 0.9], false)?;
    let from = soles(&drive.character()?);
    drive.run(ahead(1.0), 3.0);
    let (at, bike) = (
        soles(&drive.character()?),
        drive.body()?.body.pos.metres_f32(),
    );
    let gap = bike[0] - at[0];
    check(
        (gap - 3.78).abs() < 0.05 && at[0] - from[0] > 1.0,
        format!(
            "it walked {:.2} m and stopped {gap:.2} m before the middle of the bike",
            at[0] - from[0]
        ),
    )
}

fn floats() -> Result<String, String> {
    let mut drive = Drive::new(BIKE, [0.0, 4.0, 2.0], false)?;
    let mut lowest = f32::MAX;
    for _ in 0..4 * TICKS_A_SECOND {
        drive.step(Command::default(), None);
        lowest = lowest.min(drive.body()?.body.pos.metres_f32()[2]);
    }
    let body = drive.body()?.body;
    let height = body.pos.metres_f32()[2];
    check(
        (height - 0.9).abs() < 0.02 && length(body.vel) < 0.01 && lowest > 0.3,
        format!("dropped from 2 m it floats {height:.3} m high and was never under {lowest:.2} m"),
    )
}

fn speeds() -> Result<String, String> {
    let mut drive = Drive::riding()?;
    drive.run(ahead(1.0), 5.0);
    let full = length(drive.body()?.body.vel);
    drive.run(holding(ahead(1.0), vehicle_buttons::BRAKE), 3.0);
    let braked = length(drive.body()?.body.vel);
    let mut drive = Drive::riding()?;
    drive.run(holding(ahead(1.0), vehicle_buttons::BOOST), 4.0);
    let boost = length(drive.body()?.body.vel);
    let height = drive.body()?.body.pos.metres_f32()[2];
    check(
        (full - 45.0).abs() < 0.5
            && (boost - 70.0).abs() < 0.5
            && braked < 0.1
            && (height - 0.9).abs() < 0.1,
        format!(
            "{full:.1} m/s, with boost {boost:.1} m/s at a height of {height:.2} m, {braked:.2} m/s after braking"
        ),
    )
}

fn turns() -> Result<String, String> {
    let mut drive = Drive::riding()?;
    let from = heading(&drive.body()?.body);
    drive.run(turning(ahead(0.5), [0.0, 1.0, 0.0]), 1.0);
    let to = heading(&drive.body()?.body);
    let turned = to - from;
    // It needs an eighth of a second to begin the turn.
    check(
        turned > 85.0 && turned < 110.0,
        format!("{turned:.1} degrees to the left in the first second"),
    )
}

fn wall() -> Result<String, String> {
    let mut drive = Drive::riding()?;
    let mut furthest = f32::MIN;
    for _ in 0..8 * TICKS_A_SECOND {
        drive.step(holding(ahead(1.0), vehicle_buttons::BOOST), None);
        furthest = furthest.max(drive.body()?.body.pos.metres_f32()[0]);
    }
    let body = drive.body()?.body;
    let gap = WALL_M - furthest;
    check(
        gap > 3.3 && gap < 3.6 && length(body.vel) < 1.0,
        format!(
            "its middle came within {gap:.2} m of the wall, and it goes {:.2} m/s",
            length(body.vel)
        ),
    )
}

/// A bike drives against the end of a railing that fits between its two front ends, as the railing
/// of a bridge does. It stands still there and shows no speed.
fn railing() -> Result<String, String> {
    const RAIL_M: f32 = 30.0;
    let rail = Solid::level([RAIL_M, 1.85, -1.0], [RAIL_M + 20.0, 2.15, 4.0]);
    let solids = BoxWorld::floor(1_000.0, 0.0, 1.0).with(rail);
    let mut drive = Drive::with(BIKE, [0.0, 2.0, 0.9], false, (solids, vehicles()?))?;
    drive.enter(0);
    drive.seated(0)?;
    drive.run(ahead(1.0), 6.0);
    let (mut fastest, mut least, mut most) = (0.0_f32, f32::MAX, f32::MIN);
    for _ in 0..2 * TICKS_A_SECOND {
        drive.step(ahead(1.0), None);
        let body = drive.body()?.body;
        let gap = RAIL_M - body.pos.metres_f32()[0];
        fastest = fastest.max(length(body.vel));
        (least, most) = (least.min(gap), most.max(gap));
    }
    check(
        fastest < 1.0 && least > 0.4 && most < 0.9 && most - least < 0.05,
        format!(
            "its middle stays {least:.2} m to {most:.2} m in front of the railing, and it goes no faster than {fastest:.2} m/s"
        ),
    )
}

fn flies() -> Result<String, String> {
    let mut drive = Drive::flying()?;
    // Up and away from the ground first.
    drive.run(turning(Command::default(), [1.0, 0.0, 0.0]), 1.0);
    drive.run(ahead(1.0), 7.0);
    let body = drive.body()?.body;
    let (full, nose) = (length(body.vel), body.rot.turn_f32([1.0, 0.0, 0.0]));
    let along = dot(body.vel.map(f64::from), nose.map(f64::from)) as f32;
    drive.run(Command::default(), 6.0);
    let stopped = length(drive.body()?.body.vel);
    check(
        (full - 180.0).abs() < 1.0 && along > 0.999 * full && nose[2] > 0.5 && stopped < 0.1,
        format!(
            "{full:.1} m/s along its nose, which points up by {:.1} degrees, and {stopped:.2} m/s without throttle",
            nose[2].asin().to_degrees()
        ),
    )
}

fn assist_off() -> Result<String, String> {
    let mut drive = Drive::flying()?;
    drive.run(turning(Command::default(), [1.0, 0.0, 0.0]), 1.0);
    drive.run(ahead(1.0), 3.0);
    let before = drive.body()?.body.vel;
    let free = holding(Command::default(), vehicle_buttons::ASSIST_OFF);
    drive.run(turning(free, [0.0, 1.0, 0.0]), 2.0);
    let after = drive.body()?.body;
    let change = length(std::array::from_fn(|axis| after.vel[axis] - before[axis]));
    let nose = after.rot.turn_f32([1.0, 0.0, 0.0]);
    let along = dot(after.vel.map(f64::from), nose.map(f64::from)) as f32;
    let speed = length(after.vel);
    check(
        change < 0.01 && along < 0.7 * speed,
        format!("it kept its {speed:.1} m/s and turned its nose away, {along:.1} m/s along it"),
    )
}

/// The player on foot next to a new `vehicle` at `at`, in KOTOR's combat mode.
fn in_kotors_mode(vehicle: &str, at: [f64; 3], space: bool) -> Result<Drive, String> {
    use sim::hooks::ModeCaps;
    let caps = ModeCaps::COMBAT_ACTION | ModeCaps::FORCE_CAST | ModeCaps::ITEMS_COMBAT;
    let level = run_over::as_in_kotor(level_on(ground(), vehicles()?)?, caps);
    let mut drive = Drive::in_level(level, space)?.parked(vehicle, at, space)?;
    drive.enter(0);
    drive.seated(0)?;
    Ok(drive)
}

/// KOTOR's combat mode takes the keys for up, down and the attacks away from a character on
/// foot. In the seat of a ship these keys belong to the ship.
fn keys_in_kotors_mode() -> Result<String, String> {
    let mut drive = in_kotors_mode(COURIER, [-6.5, -0.6, 1.0], true)?;
    let mut heights = vec![drive.body()?.body.pos.metres_f32()[2]];
    for up in [127, -127] {
        let command = Command {
            up,
            ..Command::default()
        };
        drive.run(command, 1.0);
        drive.run(Command::default(), 3.0);
        heights.push(drive.body()?.body.pos.metres_f32()[2]);
    }
    let fire = Command {
        buttons: buttons::ATTACK,
        ..Command::default()
    };
    let mut most = 0;
    for _ in 0..TICKS_A_SECOND {
        drive.step(fire, None);
        most = most.max(drive.snapshot()?.shots.len());
    }
    let (rises, sinks) = (heights[1] - heights[0], heights[1] - heights[2]);
    check(
        rises > 1.0 && sinks > 1.0 && most > 0,
        format!(
            "it rose by {rises:.1} m, sank by {sinks:.1} m and had up to {most} shots in the air"
        ),
    )
}

/// A rider in KOTOR's combat mode gets off a bike while the key for a jump is down. The
/// character does not jump, because nobody jumps on foot in this mode.
fn gets_off_in_kotors_mode() -> Result<String, String> {
    let mut highest = Vec::new();
    for up in [0, 127] {
        let mut drive = in_kotors_mode(BIKE, [0.0, 2.0, 0.9], false)?;
        let mut command = Command {
            up,
            buttons: buttons::USE,
            ..Command::default()
        };
        let mut most = f32::MIN;
        for _ in 0..2 * TICKS_A_SECOND {
            drive.step(command, None);
            if drive.seated(0).is_err() {
                most = most.max(drive.character()?.origin[2] * UNIT);
            }
            command.buttons = 0;
        }
        if drive.seated(0).is_ok() {
            return Err("the rider is still on the bike".into());
        }
        highest.push(most);
    }
    check(
        (highest[0] - highest[1]).abs() < 0.01,
        format!("the highest place was at {highest:.2?} m without and with the key"),
    )
}

/// The pilot talks for 2 seconds. The ship flies on with the throttle that it had, or with its
/// order. No key moves it in the meantime, and the use key does not get the pilot out of the seat.
fn talks() -> Result<String, String> {
    use script_ncs::vm::ObjectId;
    use sim::script::dialogue::Conversation;
    let mut said = Vec::new();
    for order in [None, Some(HelmOrder::Course { speed: 128 })] {
        let mut drive = Drive::flying()?;
        // The ship does not reach the wall of this level until the end.
        drive.run(ahead(1.0), 1.5);
        if let Some(order) = order {
            drive.step(Command::default(), Some(Action::OrderHelm(order)));
            drive.run(Command::default(), 0.5);
        }
        let before = drive.body()?.body;
        let (mut snapshot, pilot) = (drive.snapshot()?, ObjectId(drive.player.0));
        // Space never stops for a conversation.
        snapshot.talk.conversations.push(Conversation {
            id: 1,
            dialog: "call".into(),
            owner: pilot,
            pc: pilot,
            asker: pilot,
            speaker: pilot,
            listener: pilot,
            listener_now: pilot,
            until_ms: u64::MAX,
            paused: true,
            party: true,
            runs_on: true,
            ..Conversation::default()
        });
        let world = SimWorld::from_snapshot(&snapshot, drive.level.clone())
            .map_err(|error| error.to_string())?;
        drive.universe.put_world(CELL, world)?;
        drive.run(Command::default(), 1.0);
        let pressed = Command {
            buttons: buttons::USE,
            ..turning(Command::default(), [0.0, 1.0, 0.0])
        };
        drive.run(pressed, 1.0);
        let still_talks = drive.snapshot()?.talk.conversations.len() == 1;
        let (after, seat) = (drive.body()?.body, drive.seat()?);
        let has_order = drive.state()?.helm.is_some();
        let (speed, flown) = (length(before.vel), length(after.pos.minus(before.pos)));
        let [was, is] = [before, after].map(|body| body.rot.turn_f32([1.0, 0.0, 0.0]));
        let turned = vehicle_api::apart(was, is);
        let goes_on = match order {
            // The ship still gets faster.
            None => flown > 2.0 * speed && turned < 1.0,
            Some(_) => flown > speed,
        };
        said.push(format!(
            "with the order {order:?} the ship had {speed:.0} m/s, flew {flown:.0} m in 2 s and turned by {turned:.1} degrees. The conversation went on: {still_talks}, the seat is {seat:?}, and the ship has an order: {has_order}"
        ));
        let is_right = goes_on && still_talks && seat == Some(0) && has_order == order.is_some();
        if !is_right || speed < 10.0 {
            return Err(said.join(". "));
        }
    }
    Ok(said.join(". "))
}

/// A saved game goes on in the same way as the game that was not saved, and so
/// does a client that predicts its own vehicle.
fn goes_on() -> Result<String, String> {
    let command = turning(ahead(0.8), [0.0, 0.4, 0.0]);
    goes_on_in(&mut Drive::riding()?, command)
}

/// The same check for the vehicle that the player of `drive` steers with `command`.
fn goes_on_in(drive: &mut Drive, command: Command) -> Result<String, String> {
    drive.run(command, 1.0);
    goes_on_from_here(drive, command)
}

/// The same from this moment on.
fn goes_on_from_here(drive: &mut Drive, command: Command) -> Result<String, String> {
    let head = drive.universe.to_head().encode();
    let load = |level: &Level| {
        let head = UniverseHead::decode(&head).map_err(|error| error.to_string())?;
        Universe::from_head(&head, |_| level.clone(), UniverseLoadPolicy::default())
            .map(|loaded| loaded.universe)
            .map_err(|error| error.to_string())
    };
    let (mut saved, mut client) = (load(&drive.level)?, load(&drive.level)?);
    let mut input = TickInput::default();
    input.insert(PLAYER, command);
    for _ in 0..TICKS_A_SECOND {
        let own = drive.step(command, None);
        let step = saved.step(drive.tick, &input, TICK_MS, StepReason::Authority);
        if step.universe_hash() != own.universe_hash() {
            return Err(format!("the loaded game differs in tick {}", drive.tick));
        }
        client.step(drive.tick, &input, TICK_MS, StepReason::Predict);
        let bodies = [&mut drive.universe, &mut client]
            .map(|universe| universe.craft(drive.craft).and_then(|craft| craft.body));
        if bodies[0] != bodies[1] {
            return Err(format!(
                "the client has the vehicle elsewhere in tick {}: {bodies:?}",
                drive.tick
            ));
        }
    }
    Ok(format!("the same for {TICKS_A_SECOND} ticks"))
}

/// The console puts bikes next to a player until there is no room left. The
/// player stands in a yard of 24 m by 24 m with walls around it.
fn called() -> Result<String, String> {
    let walls = [
        ([-12.5, -12.5, -1.0], [-12.0, 12.5, 5.0]),
        ([12.0, -12.5, -1.0], [12.5, 12.5, 5.0]),
        ([-12.5, -12.5, -1.0], [12.5, -12.0, 5.0]),
        ([-12.5, 12.0, -1.0], [12.5, 12.5, 5.0]),
    ];
    let mut yard = BoxWorld::floor(1_000.0, 0.0, 1.0);
    for (low, high) in walls {
        yard = yard.with(Solid::level(low, high));
    }
    let boosted = parse_record_toml(BOOSTED, "boost.rec.toml")?;
    let records = vehicle_builtin::records()?.with(&[("probe.boost".into(), boosted)])?;
    let mut drive = Drive::on_foot(yard, checked(&records)?, false)?;
    let mut bikes = drive.call(BIKE)?;
    let [(first, state)] = bikes.as_slice() else {
        let (told, count) = (drive.notices(), bikes.len());
        return Err(format!("{count} vehicles after one order, and {told:?}"));
    };
    let middle = (state.body.ok_or("the bike has no body")?.body.pos).metres_f32();
    let away = length([middle[0], middle[1], 0.0]);
    drive.craft = *first;
    let mut told = drive.notices();
    while !told.contains(&Notice::Cheat(Outcome::NoRoom)) {
        if bikes.len() > 20 {
            return Err("more than 20 bikes had room".into());
        }
        bikes = drive.call(BIKE)?;
        told = drive.notices();
    }
    let parts = (bikes.iter())
        .filter_map(|(_, state)| state.systems.as_ref())
        .flat_map(|systems| systems.parts.iter().map(|part| part.instance.0));
    let numbers: std::collections::BTreeSet<u64> = parts.filter(|number| *number > 0).collect();
    let outside = (bikes.iter()).any(|(_, state)| {
        let at = (state.body).map_or([0.0; 3], |craft| craft.body.pos.metres_f32());
        at[0].abs() > 12.0 || at[1].abs() > 12.0
    });
    for (name, wanted) in [
        ("probe.boost:vehicle/none", Outcome::Unknown),
        ("probe.boost:vehicle/tug", Outcome::WrongPlace),
        (COURIER, Outcome::NoRoom),
    ] {
        let count = drive.call(name)?.len();
        let told = drive.notices();
        if count != bikes.len() || !told.contains(&Notice::Cheat(wanted)) {
            return Err(format!("{name} was not refused: {told:?}"));
        }
    }
    drive.enter(0);
    drive.seated(0)?;
    check(
        bikes.len() > 2 && numbers.len() == bikes.len() && !outside,
        format!(
            "the first bike is {away:.1} m away, {} bikes had room, and their parts have the numbers {numbers:?}",
            bikes.len()
        ),
    )
}

/// A bike that belongs to an area is there when the player comes, and also after
/// the player has been elsewhere. The player leaves the area from the saddle.
fn waits_in_its_area() -> Result<String, String> {
    let catalog = Arc::new(vehicles()?);
    let area = |name: &str, crafts: Vec<LevelCraft>| -> Result<Level, String> {
        let mut module = empty_module()?;
        module.name = name.into();
        let library = sim::probe::library_of([], sim::inventory::Catalog::default());
        Ok(
            Level::new(name, Arc::new(ground()), Arc::new(AnimTable::stand_in()))
                .with_stage_plugins(Vec::new())
                .with_module(module)
                .with_scripts(library)
                .with_vehicles(Arc::clone(&catalog))
                .with_crafts(crafts),
        )
    };
    let bike = LevelCraft {
        vehicle: InternId::of(BIKE),
        at: [0.0, 2.0, 0.9],
        yaw_deg: 90.0,
        pilot: None,
        is_wreck: false,
    };
    let (home, away) = (area("home", vec![bike])?, area("away", Vec::new())?);
    let start = Level::arena().with_stage_plugins(Vec::new());
    let error = |error: sim::InstallError| error.to_string();
    let mut world = SimWorld::new(WorldConfig::one_seat(), start).map_err(error)?;
    let mut tick = 0;
    let mut step = |world: &mut SimWorld, action: Option<Action>| {
        tick += 1;
        let mut input = TickInput::default();
        input.insert(PLAYER, Command::default());
        if let Some(action) = action {
            input.act(PLAYER, action);
        }
        sim::step(world, tick, &input, TICK_MS, StepReason::Authority);
        world.snapshot()
    };
    let bikes = |snapshot: &Snapshot| -> Vec<(SimId, Option<SimId>)> {
        (snapshot.crafts.iter())
            .filter(|(_, state)| state.body.is_some())
            .map(|(id, state)| {
                let seat = state.seats.as_ref().and_then(|seats| seats.0.first());
                (*id, seat.and_then(|seat| seat.occupant))
            })
            .collect()
    };
    let riders = |snapshot: &Snapshot| {
        (snapshot.crafts.iter())
            .filter(|(_, state)| state.attached.is_some())
            .count()
    };

    world.install(home.clone(), None).map_err(error)?;
    let first = bikes(&step(&mut world, None));
    let [(vehicle, None)] = first[..] else {
        return Err(format!("the new area has the bikes {first:?}"));
    };
    let mounted = step(&mut world, Some(Action::EnterSeat { vehicle, seat: 0 }));
    if riders(&mounted) != 1 {
        return Err("the player did not sit down".into());
    }
    world.install(away, None).map_err(error)?;
    let elsewhere = step(&mut world, None);
    if !elsewhere.crafts.is_empty() {
        return Err(format!("the other area has {:?}", elsewhere.crafts));
    }
    // The bike is in a saved game of the other area too.
    let read = Snapshot::decode(&elsewhere.encode()).map_err(|error| error.to_string())?;
    let kept = read
        .stash
        .iter()
        .map(|left| left.crafts.len())
        .sum::<usize>();
    world.install(home, None).map_err(error)?;
    let back = step(&mut world, None);
    let again = step(&mut world, Some(Action::EnterSeat { vehicle, seat: 0 }));
    check(
        kept > 0 && bikes(&back) == first && riders(&back) == 0 && riders(&again) == 1,
        format!(
            "it is the same bike with a free seat: {:?}. The player sat down again: {}",
            bikes(&back),
            riders(&again) == 1
        ),
    )
}

/// The longest tick that a server may use. The game uses [`TICK_MS`].
const SLOW_TICK_MS: u32 = 32;

/// How much a number may change with the length of the tick, as a share of it.
const TICK_SHARE: f32 = 0.03;

/// A vehicle handles the same on a server with long ticks. The numbers of a test
/// drive differ by a few hundredths at most. A way to stop can also be longer by
/// what the vehicle goes in one long tick, because it cannot stop within a tick.
fn any_tick(vehicle: &str, medium: Medium) -> Result<String, String> {
    any_tick_of(&vehicles()?, vehicle, medium)
}

/// [`any_tick`] for a vehicle of `catalog`.
fn any_tick_of(catalog: &VehicleCatalog, vehicle: &str, medium: Medium) -> Result<String, String> {
    let def = (catalog.vehicle(InternId::of(vehicle))).ok_or("there is no such vehicle")?;
    let gravity = rules::movement::air::GRAVITY * UNIT;
    let drive = |msec| {
        let result = trial(catalog, def, medium, gravity, msec);
        result.ok_or("the vehicle cannot move there")
    };
    let numbers = |result: &Trial| {
        let stop = |stop: Option<Stop>| stop.map_or(0.0, |stop| stop.metres);
        [
            ("height", result.height_m.unwrap_or(0.0)),
            ("top speed", result.top_speed),
            ("time to 90% of it", result.nearly_top_s),
            ("speed with boost", result.boost_speed.unwrap_or(0.0)),
            ("way to stop with the brake", stop(result.brakes)),
            ("way to stop without the throttle", stop(result.coasts)),
            ("pitch", result.turns[0]),
            ("turn", result.turns[1]),
            ("roll", result.turns[2]),
            ("turn at top speed", result.turns_at_speed),
            ("circle", result.circle_m.unwrap_or(0.0)),
        ]
    };
    let (fast, slow) = (numbers(&drive(TICK_MS)?), numbers(&drive(SLOW_TICK_MS)?));
    let mut worst = (0.0_f32, "", 0.0, 0.0);
    let one_tick = fast[1].1 * SLOW_TICK_MS as f32 / 1_000.0;
    for ((name, a), (_, b)) in fast.into_iter().zip(slow) {
        if name.starts_with("way to stop") && (a - b).abs() <= one_tick {
            continue;
        }
        let share = (a - b).abs() / a.abs().max(0.001);
        if share > worst.0 {
            worst = (share, name, a, b);
        }
    }
    let (share, name, a, b) = worst;
    check(
        share <= TICK_SHARE,
        format!(
            "with ticks of {TICK_MS} ms and of {SLOW_TICK_MS} ms the largest difference is {:.2}% ({name}: {a:.2} and {b:.2})",
            share * 100.0
        ),
    )
}

/// The pilot of a ship is knocked out in open space. There is nothing to fall onto, so the
/// character stays in the seat. The ship does nothing until the character gets up.
fn faints_in_space() -> Result<String, String> {
    // With ground below the ship, the character would fall out of the seat onto it.
    let nothing = (BoxWorld::new(), vehicles()?);
    let mut drive = Drive::with(COURIER, [-6.5, -0.6, 1.0], true, nothing)?;
    drive.enter(0);
    drive.seated(0)?;
    drive.run(ahead(1.0), 1.0);
    let mut seen = vec![(drive.seat()?, drive.body()?.control.throttle)];
    let player = drive.player;
    let cell = drive.universe.cell_mut(CELL).ok_or("no cell")?;
    if !cell.sim_mut().knock_out(player, 2_000) {
        return Err("the player is gone".into());
    }
    for seconds in [1.0, 3.0] {
        drive.run(ahead(1.0), seconds);
        seen.push((drive.seat()?, drive.body()?.control.throttle));
    }
    let [before, during, after] = seen[..] else {
        return Err("something is missing".into());
    };
    check(
        before.0 == Some(0) && before.1 > 0 && during == (Some(0), 0) && after == before,
        format!(
            "the seat and the throttle were {before:?} before that, {during:?} while the pilot was knocked out and {after:?} after that"
        ),
    )
}

/// The probe group `seats`.
pub fn seats() -> Checks {
    let mut checks: Checks = vec![
        ("a character enters a seat", enters()),
        ("a running character sits still in a seat", sits_still()),
        ("a seat out of reach is refused", too_far()),
        ("the pilot changes to another seat", changes()),
        ("the use key leaves the seat", leaves()),
        (
            "a character jumps off a moving bike",
            leaves_while_driving(),
        ),
        ("a pilot is knocked out in open space", faints_in_space()),
    ];
    checks.extend(getting_in::probes());
    checks.extend(faints::probes());
    checks
}

/// The probe group `hover`.
pub fn hover() -> Checks {
    vec![
        ("a bike floats at its height", floats()),
        ("a bike has the speeds of its record", speeds()),
        ("a bike turns to the left", turns()),
        ("a bike stops at a thin wall", wall()),
        ("a bike stands still at the end of a railing", railing()),
        ("the console puts bikes next to a player", called()),
        ("a character walks into a bike", bumps_into_hull()),
        ("a loaded game and a client go on the same way", goes_on()),
        (
            "a bike waits in the area that it is in",
            waits_in_its_area(),
        ),
        (
            "a bike handles the same with long ticks",
            any_tick(BIKE, Medium::Air),
        ),
    ]
}

/// The probe group `ships`.
pub fn ships() -> Checks {
    vec![
        ("a ship flies along its nose", flies()),
        ("a ship drifts without its assist", assist_off()),
        ("a conversation during flight", talks()),
        (
            "the keys of a pilot in KOTOR's combat mode",
            keys_in_kotors_mode(),
        ),
        (
            "a rider gets off with the key for a jump down",
            gets_off_in_kotors_mode(),
        ),
        (
            "a ship handles the same with long ticks",
            any_tick(COURIER, Medium::Vacuum),
        ),
    ]
}
