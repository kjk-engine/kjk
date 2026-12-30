//! Checks of what characters do with their own weapons in the seats of vehicles, and of what
//! characters on foot do about the vehicles near them.

use std::sync::Arc;

use record::parse_record_toml;
use sim::combat::sheet::{Sheet, factions};
use sim::module::{ObjectData, Placement, Repute};
use sim::motion::AnimTable;
use sim::moves::view_angles;
use sim::probe::{Checks, check};
use sim::{Command, Level, Universe, buttons};
use sim_core::{CraftPos, InternId, SimId};
use sim_world::craft::{CraftPilot, Order};
use sim_world::muzzle;
use vehicle_api::VehicleCatalog;

use super::*;
use crate::guns::{WHOLE, put, put_as};

const TRUCK: &str = "probe.on_foot:vehicle/truck";
const FORTRESS: &str = "probe.on_foot:vehicle/fortress";
const REGULAR: &str = "kjk.vehicles:pilot/regular";

/// Hit points of the people in these checks. They live through every fight.
const HP: u16 = 1_000;

/// A light vehicle with a free gun, and a heavy one that no hand weapon can hurt.
const RECORDS: &str = r#"
schema = 1

[[records]]
record = "probe.on_foot:vehicle/truck"
[records.fields]
name = "Gun truck"
mass_kg = 1400
hull = [{ at = [0.0, 0.0, 0.2], half = [2.0, 1.0, 0.6] }]
hull_points = 400
armour = "light"
tuning = { air = "kjk.vehicles:handling/speeder_hover" }
[records.fields.seats.pilot]
kind = "pilot"
at = [0.9, 0.0, 0.3]
channels = ["flight"]
[records.fields.seats.gunner]
order = 1
kind = "gunner"
at = [-0.8, 0.0, 0.5]
channels = ["turret", "weapon.1"]
[records.fields.hardpoints.turret]
kinds = ["weapon"]
size = 2
at = [-0.8, 0.0, 1.4]
half = [0.4, 0.4, 0.4]
arc = { yaw_deg = [-180.0, 180.0], pitch_deg = [-10.0, 60.0], turn_deg_s = 90.0 }
group = 1
[records.fields.loadout]
turret = "kjk.vehicles:part/twin_laser_turret"

[[records]]
record = "probe.on_foot:vehicle/fortress"
[records.fields]
name = "Fortress"
mass_kg = 60000
hull = [{ at = [0.0, 0.0, 0.6], half = [3.0, 2.0, 1.2] }]
hull_points = 4000
armour = "capital"
tuning = { air = "kjk.vehicles:handling/speeder_hover" }
[records.fields.seats.pilot]
kind = "pilot"
at = [0.9, 0.0, 0.3]
channels = ["flight"]
[records.fields.hardpoints.turret]
kinds = ["weapon"]
size = 2
at = [0.0, 0.0, 2.2]
half = [0.4, 0.4, 0.4]
arc = { yaw_deg = [-180.0, 180.0], pitch_deg = [-10.0, 60.0], turn_deg_s = 90.0 }
[records.fields.loadout]
turret = "kjk.vehicles:part/twin_laser_turret"
"#;

fn catalog() -> Result<VehicleCatalog, String> {
    let ours = parse_record_toml(RECORDS, "on_foot.rec.toml")?;
    checked(&vehicle_builtin::records()?.with(&[("probe.on_foot".into(), ours)])?)
}

/// A soldier with a blaster pistol, who hits often. `armed` without it has bare hands.
fn soldier(sheet: &mut Sheet, armed: bool) {
    *sheet = Sheet {
        max_hp: HP,
        faction: sheet.faction,
        bab: 20,
        ..if armed {
            Sheet::dev_soldier()
        } else {
            Sheet::commoner()
        }
    };
}

/// Somebody of the enemy's faction at `at`, in metres.
fn enemy(at: [f32; 3], armed: bool) -> ObjectData {
    let faction = factions::HOSTILE_1;
    let mut sheet = Sheet::commoner();
    sheet.faction = faction;
    soldier(&mut sheet, armed);
    ObjectData {
        sheet: Some(sheet),
        faction,
        ..ObjectData::unknown("probe_enemy", at, 180.0)
    }
}

/// The player on level ground among `people`, with the combat of the game.
fn among(people: Vec<ObjectData>) -> Result<Drive, String> {
    let mut module = empty_module()?;
    module.repute = Repute::at_war([factions::PLAYER, factions::HOSTILE_1]);
    (module.placements).extend(people.into_iter().map(Placement::Own));
    let library = sim::probe::library_of([], sim::inventory::Catalog::default());
    let level = Level::new(
        "ground",
        Arc::new(ground()),
        Arc::new(AnimTable::stand_in()),
    )
    .with_stage_plugins(combat_builtin::stage_plugins())
    .with_module(module)
    .with_scripts(library)
    .with_nav(scripts::floor())
    .with_vehicles(Arc::new(catalog()?));
    Drive::in_level(level, false)
}

/// The player on foot with a bike to the left, and somebody at `at` whom the player can talk to.
/// `at` is in metres, and the player looks along the first axis.
pub fn beside_a_talker(at: [f32; 3]) -> Result<Drive, String> {
    let faction = factions::NEUTRAL;
    let talker = ObjectData {
        sheet: Some(Sheet {
            max_hp: HP,
            faction,
            ..Sheet::commoner()
        }),
        faction,
        conversation: "probe_talk".into(),
        ..ObjectData::unknown("probe_talker", at, 180.0)
    };
    among(vec![talker])?.parked(BIKE, [0.0, 2.0, 0.9], false)
}

/// Gives the cell of `universe` rules in which `share` thousandths of the people jump out of the
/// way of a vehicle.
pub(crate) fn dodging(universe: &mut Universe, share: u16) -> Result<(), String> {
    let mut book = rules::RuleBook::defaults();
    book.vehicles.minds.dodge_share = share;
    let cell = universe.cell_mut(CELL).ok_or("no cell")?;
    cell.sim_mut().set_rules(Arc::new(book));
    Ok(())
}

/// A person as the cell has them now.
#[derive(Debug, Clone, Copy)]
struct Seen {
    id: SimId,
    /// In hundredths.
    hp: i32,
    /// Where the soles are, in metres.
    at: [f32; 3],
}

/// The only creature of the level.
fn person(drive: &mut Drive) -> Result<Seen, String> {
    let player = drive.player;
    let now = drive.snapshot()?;
    let other = |entity: &&sim::EntityState| entity.id != player && entity.fighter.is_some();
    let entity = (now.entities.iter()).find(other).ok_or("nobody is there")?;
    Ok(Seen {
        id: entity.id,
        hp: entity.fighter.ok_or("no fighter")?.hp,
        at: soles(&entity.player.ok_or("no body")?),
    })
}

/// How many bolts of characters fly in the cell now.
fn bolts(drive: &mut Drive) -> Result<usize, String> {
    let now = drive.snapshot()?;
    let flies = |entity: &&sim::EntityState| entity.missile.is_some();
    Ok(now.entities.iter().filter(flies).count())
}

fn far(a: [f32; 3], b: [f32; 3]) -> f32 {
    length([a[0] - b[0], a[1] - b[1], 0.0])
}

/// The player looks at `at`, in metres, and holds the attack key.
fn shoots_at(drive: &mut Drive, at: [f32; 3]) -> Result<Command, String> {
    let eye = muzzle::eye(&drive.character()?);
    let (pitch, yaw) = muzzle::aim(eye, at.map(|metres| metres / UNIT));
    Ok(Command {
        buttons: buttons::ATTACK,
        angles: view_angles(pitch, yaw),
        ..Command::default()
    })
}

/// How many bolts the player fires in `seconds` at the only creature, and the hit points that it
/// loses.
fn attack(drive: &mut Drive, seconds: f32) -> Result<(usize, i32), String> {
    let before = person(drive)?.hp;
    let (mut most, ticks) = (0, (seconds * TICKS_A_SECOND as f32) as u64);
    for _ in 0..ticks {
        let [x, y, z] = person(drive)?.at;
        let command = shoots_at(drive, [x, y, z + 1.0])?;
        drive.step(command, None);
        most = most.max(bolts(drive)?);
    }
    Ok((most, (before - person(drive)?.hp) / 100))
}

/// The player fires a pistol from both seats of a bike, and an enemy loses points. In the closed
/// seat of a truck without a gun the attack key does nothing.
fn fires_from_open_seats() -> Result<String, String> {
    let mut said = Vec::new();
    for (vehicle, seat, name, fires) in [
        (BIKE, 0, "the pilot of a bike", true),
        (BIKE, 1, "the passenger of a bike", true),
        (TRUCK, 0, "the driver of a truck", false),
    ] {
        let mut drive = among(vec![enemy([12.0, 6.0, 0.0], false)])?;
        repairs::train(&mut drive, |sheet| soldier(sheet, true))?;
        let mut drive = drive.parked(vehicle, [0.0, 2.0, 0.9], false)?;
        drive.enter(seat);
        drive.seated(seat)?;
        let (most, lost) = attack(&mut drive, 6.0)?;
        let line = format!("{name} hurt the enemy by {lost} points");
        if fires != (most > 0) || fires != (lost > 0) {
            return Err(format!("{line} with at most {most} bolts in the air"));
        }
        said.push(line);
    }
    Ok(said.join(", "))
}

/// A bolt from a bike that drives past an enemy goes to the place that the rider looks at. It has
/// the speed of the bike on top of its own.
fn bolts_keep_the_speed() -> Result<String, String> {
    let mut drive = among(vec![enemy([0.0, 25.0, 0.0], false)])?;
    repairs::train(&mut drive, |sheet| soldier(sheet, true))?;
    let mut drive = drive.parked(BIKE, [0.0, 2.0, 0.9], false)?;
    drive.enter(0);
    drive.seated(0)?;
    drive.run(ahead(1.0), 3.0);
    let ride = length(drive.body()?.body.vel);
    let mut speeds = Vec::new();
    for yaw in [0.0, 90.0] {
        let mut found = None;
        for _ in 0..2 * TICKS_A_SECOND {
            let command = Command {
                buttons: buttons::ATTACK,
                angles: view_angles(0.0, yaw),
                ..ahead(1.0)
            };
            drive.step(command, None);
            let now = drive.snapshot()?;
            let bolt = now.entities.iter().rev().find_map(|entity| entity.missile);
            found = found.or(bolt.map(|bolt| bolt.velocity.map(|part| part * UNIT)));
        }
        speeds.push(found.ok_or("no bolt was fired")?);
        drive.run(ahead(1.0), 3.0);
    }
    let [ahead, aside] = [length(speeds[0]), length(speeds[1])];
    let turned = speeds[1][0].abs() / aside;
    check(
        ride > 20.0 && ahead - aside > ride * 0.8 && turned < 0.1,
        format!(
            "from a bike with {ride:.1} m/s a bolt to the front has {ahead:.1} m/s and one to the side {aside:.1} m/s"
        ),
    )
}

/// An AI pilot of the player's side that stays where it is.
fn waits_at(at: [f32; 3]) -> Result<CraftPilot, String> {
    let place = CraftPos::from_metres(at.map(f64::from)).ok_or("the place is out of reach")?;
    Ok(CraftPilot {
        order: Order::Hold(place),
        ..CraftPilot::new(InternId::of(REGULAR), factions::PLAYER)
    })
}

/// A soldier shoots at a bike of the enemy, and its bolts hurt the bike.
fn shoots_at_vehicles() -> Result<String, String> {
    let mut drive = among(vec![enemy([20.0, 0.0, 0.0], true)])?;
    let at = [20.0, 14.0, 0.9];
    let bike = put(
        &mut drive,
        BIKE,
        at,
        (0.0, [0.0; 3]),
        (WHOLE, Some(waits_at(at)?)),
    )?;
    let hull = |drive: &mut Drive| -> Result<i32, String> {
        let state = drive.universe.craft(bike).ok_or("the bike is gone")?;
        Ok(state.systems.ok_or("no systems")?.hull)
    };
    let before = hull(&mut drive)?;
    drive.run(Command::default(), 10.0);
    let lost = before - hull(&mut drive)?;
    check(
        lost > 0,
        format!("the hull of the bike lost {lost} of {before} points in 10 s"),
    )
}

/// Somebody whose weapon does nothing to an armed vehicle of the enemy runs away from it.
fn flees() -> Result<String, String> {
    let start = [18.0, 0.0, 0.0];
    let mut drive = among(vec![enemy(start, true)])?;
    let at = [18.0, 12.0, 1.0];
    let pilot = waits_at(at)?;
    put_as(&mut drive, FORTRESS, at, (0.0, [0.0; 3]), |craft| {
        craft.pilot = Some(pilot);
        // It is the look of the vehicle that they run from. Its gun stays cold.
        let parts = craft.systems.iter_mut().flat_map(|own| &mut own.parts);
        parts.for_each(|part| part.on = false);
    })?;
    let before = far(person(&mut drive)?.at, at);
    drive.run(Command::default(), 2.5);
    let after = far(person(&mut drive)?.at, at);
    check(
        after > before + 5.0,
        format!("they were {before:.1} m from it, and {after:.1} m after 2.5 s"),
    )
}

/// The player drives at somebody. With the rule at 1,000 thousandths they jump aside, and with 0
/// the bike hits them.
fn jumps_aside() -> Result<String, String> {
    let mut said = Vec::new();
    for share in [1_000, 0] {
        let drive = among(vec![enemy([28.0, 2.0, 0.0], false)])?;
        let mut drive = drive.parked(BIKE, [0.0, 2.0, 0.9], false)?;
        dodging(&mut drive.universe, share)?;
        drive.enter(0);
        drive.seated(0)?;
        let before = person(&mut drive)?;
        drive.run(ahead(1.0), 5.0);
        let after = person(&mut drive)?;
        let lost = (before.hp - after.hp) / 100;
        if (share == 0) != (lost > 0) {
            return Err(format!(
                "with {share} thousandths they lost {lost} points and went from {:?} to {:?}",
                before.at, after.at
            ));
        }
        said.push(format!("with {share} thousandths they lost {lost} points"));
    }
    Ok(said.join(", and "))
}

/// Somebody with bare hands gets to the free gun of a truck when the player drives a bike nearby,
/// and stays on foot when nobody is a danger.
fn mans_a_gun() -> Result<String, String> {
    let mut said = Vec::new();
    for is_alarmed in [true, false] {
        let mut drive = among(vec![enemy([20.0, 10.0, 0.0], false)])?;
        let truck = put(
            &mut drive,
            TRUCK,
            [20.0, 18.0, 0.9],
            (0.0, [0.0; 3]),
            (WHOLE, None),
        )?;
        let mut drive = drive.parked(BIKE, [0.0, 2.0, 0.9], false)?;
        if is_alarmed {
            drive.enter(0);
            drive.seated(0)?;
        }
        let who = person(&mut drive)?.id;
        let mut took = None;
        for tick in 0..15 * TICKS_A_SECOND {
            drive.step(Command::default(), None);
            let state = drive.universe.craft(truck).ok_or("the truck is gone")?;
            let seats = state.seats.ok_or("the truck has no seats")?.0;
            if seats[1].occupant == Some(who) {
                took = Some(tick as f32 / TICKS_A_SECOND as f32);
                break;
            }
        }
        if took.is_some() != is_alarmed {
            return Err(format!(
                "with an enemy vehicle nearby {is_alarmed}, they sat at the gun after {took:?} s"
            ));
        }
        said.push(match took {
            Some(after) => format!("they sat at the gun after {after:.1} s"),
            None => "without an enemy vehicle they stayed on foot".to_string(),
        });
    }
    Ok(said.join(", and "))
}

/// A saved game goes on in the same way in the middle of a fight between a rider with a pistol and
/// a soldier.
fn goes_on() -> Result<String, String> {
    let mut drive = among(vec![enemy([14.0, 6.0, 0.0], true)])?;
    repairs::train(&mut drive, |sheet| soldier(sheet, true))?;
    let mut drive = drive.parked(BIKE, [0.0, 2.0, 0.9], false)?;
    drive.enter(1);
    drive.seated(1)?;
    attack(&mut drive, 1.5)?;
    let [x, y, z] = person(&mut drive)?.at;
    let command = shoots_at(&mut drive, [x, y, z + 1.0])?;
    goes_on_from_here(&mut drive, command)
}

/// The probe group `people and vehicles`.
pub fn probes() -> Checks {
    vec![
        ("a pistol from an open seat", fires_from_open_seats()),
        ("bolts keep the speed of the ride", bolts_keep_the_speed()),
        ("people shoot at vehicles", shoots_at_vehicles()),
        ("people flee from vehicles", flees()),
        ("people jump out of the way", jumps_aside()),
        ("people man a free gun", mans_a_gun()),
        ("a saved game goes on", goes_on()),
    ]
}
