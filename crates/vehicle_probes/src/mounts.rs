//! Checks of creatures that characters ride. The creature and its record are a
//! mod's, and the simulation is the game's own.

use record::parse_record_toml;
use sim::action::{Action, CheatOrder, Mark};
use sim::cheats::Rule;
use sim::combat::sheet::{Sheet, factions};
use sim::module::{ObjectData, Placement, Repute};
use sim::motion::AnimTable;
use sim::probe::{Checks, check};
use sim::{Command, Level, StepReason, TickInput, Universe, UniverseHead, UniverseLoadPolicy};
use sim_core::InternId;
use sim_core::SimId;
use sim_world::craft::vehicle_buttons;
use sim_world::notice::Notice;
use std::sync::Arc;
use vehicle_api::{Riding, VehicleCatalog};

use super::*;

const OWNER: &str = "probe.mounts";
const BANTHA: &str = "probe.mounts:mount/bantha";

/// A bantha for two. It walks for ever, trots for ten seconds and charges for
/// four.
const RECORDS: &str = r#"
schema = 1

[[records]]
record = "probe.mounts:mount/bantha"
[records.fields]
name = "Bantha"
creatures = ["Probe_Bantha"]
size_m = [4.0, 2.0, 2.6]
turn_deg_s = 60.0
accel_m_s2 = 3.0
brake_m_s2 = 6.0
rest_s = 10.0
[records.fields.gaits.walk]
speed_m_s = 2.0
turn_deg_s = 90.0
[records.fields.gaits.trot]
speed_m_s = 4.0
[records.fields.gaits.charge]
speed_m_s = 9.0
stamina_s = 4.0
turn_deg_s = 40.0
[records.fields.seats.rider]
kind = "pilot"
at = [0.2, 0.0, 2.2]
channels = ["flight"]
[records.fields.seats.passenger]
order = 1
kind = "passenger"
at = [-0.7, 0.0, 2.2]
"#;

fn catalog() -> Result<VehicleCatalog, String> {
    let ours = parse_record_toml(RECORDS, "mounts.rec.toml")?;
    checked(&vehicle_builtin::records()?.with(&[(OWNER.into(), ours)])?)
}

/// A creature of `faction` that stands 2.5 m to the left of the player.
fn creature(faction: u8) -> ObjectData {
    let sheet = Sheet {
        max_hp: 60,
        faction,
        ..Sheet::commoner()
    };
    ObjectData {
        sheet: Some(sheet),
        faction,
        ..ObjectData::unknown("probe_bantha", [0.0, 2.5, 0.0], 0.0)
    }
}

/// The player on foot, and a bantha of `faction` next to them.
fn beside(faction: u8) -> Result<Drive, String> {
    let mut module = empty_module()?;
    module.repute = Repute::at_war([factions::PLAYER, factions::HOSTILE_1]);
    module.placements.push(Placement::Own(creature(faction)));
    let library = sim::probe::library_of([], sim::inventory::Catalog::default());
    let level = Level::new(
        "ground",
        Arc::new(ground()),
        Arc::new(AnimTable::stand_in()),
    )
    .with_stage_plugins(Vec::new())
    .with_module(module)
    .with_scripts(library)
    .with_vehicles(Arc::new(catalog()?));
    let mut drive = Drive::in_level(level, false)?;
    drive.step(Command::default(), None);
    let mount = InternId::of(BANTHA);
    let found: Vec<SimId> = (drive.snapshot()?.crafts.iter())
        .filter(|(_, state)| state.body.is_some_and(|body| body.class == mount))
        .map(|(id, _)| *id)
        .collect();
    let [bantha] = found.as_slice() else {
        return Err(format!("the creatures {found:?} can be ridden"));
    };
    drive.craft = *bantha;
    Ok(drive)
}

/// The player in the first seat of the bantha.
fn mounted() -> Result<Drive, String> {
    let mut drive = beside(factions::NEUTRAL)?;
    drive.enter(0);
    drive.seated(0)?;
    Ok(drive)
}

impl Drive {
    fn pace(&mut self) -> Result<f32, String> {
        let body = self.body()?.body;
        Ok(length([body.vel[0], body.vel[1], 0.0]))
    }

    fn breath(&mut self) -> Result<Riding, String> {
        Ok(Riding::read(&self.body()?.model))
    }
}

fn sits_on_its_back() -> Result<String, String> {
    let mut drive = mounted()?;
    drive.run(turning(ahead(1.0), [0.0, 0.5, 0.0]), 3.0);
    let (body, rider) = (drive.body()?.body, drive.character()?);
    let seat = body.point([0.2, 0.0, 2.2]).map(|metres| metres as f32);
    let at = rider.origin.map(|units| units * UNIT);
    let off = length(std::array::from_fn(|axis| at[axis] - seat[axis]));
    check(
        off < 0.001 && body.pos.metres_f32()[2].abs() < 0.02,
        format!(
            "after a ride of 3 s the rider is {:.2} mm from the seat, and the bantha's soles are at {:.3} m",
            1_000.0 * off,
            body.pos.metres_f32()[2]
        ),
    )
}

fn gaits() -> Result<String, String> {
    let mut drive = mounted()?;
    drive.run(ahead(1.0), 4.0);
    let trot = drive.pace()?;
    drive.run(holding(ahead(1.0), vehicle_buttons::BRAKE), 3.0);
    let walk = drive.pace()?;
    drive.run(holding(ahead(1.0), vehicle_buttons::BOOST), 3.5);
    let charge = drive.pace()?;
    drive.run(Command::default(), 3.0);
    let stands = drive.pace()?;
    drive.run(ahead(-1.0), 2.0);
    let body = drive.body()?.body;
    let back = -body.vel[0];
    check(
        (trot - 4.0).abs() < 0.1
            && (walk - 2.0).abs() < 0.1
            && (charge - 9.0).abs() < 0.2
            && stands < 0.05
            && (back - 1.0).abs() < 0.1,
        format!(
            "{trot:.2} m/s, {walk:.2} m/s with the brake, {charge:.2} m/s with the boost, {stands:.2} m/s without a key and {back:.2} m/s backwards"
        ),
    )
}

/// It charges until it is out of breath. Then it needs three tenths of its
/// stamina before it charges again.
fn stamina() -> Result<String, String> {
    let mut drive = mounted()?;
    let charge = holding(ahead(1.0), vehicle_buttons::BOOST);
    let mut ran_ms = 0;
    let mut fastest = 0.0_f32;
    let seconds = |ms: u32| ms as f32 / 1_000.0;
    while !drive.breath()?.winded {
        drive.step(charge, None);
        fastest = fastest.max(drive.pace()?);
        ran_ms += TICK_MS;
        if ran_ms > 20_000 {
            return Err("it never gets tired".into());
        }
    }
    drive.run(charge, 2.0);
    let tired = drive.pace()?;
    let mut rest_ms = 2_000;
    while drive.breath()?.winded {
        drive.step(charge, None);
        rest_ms += TICK_MS;
        if rest_ms > 20_000 {
            return Err("it never recovers".into());
        }
    }
    drive.run(charge, 1.0);
    let again = drive.pace()?;
    check(
        fastest > 8.8
            && (tired - 4.0).abs() < 0.1
            && (4.5..6.5).contains(&seconds(ran_ms))
            && (3.0..4.5).contains(&seconds(rest_ms))
            && again > 5.0,
        format!(
            "it was out of breath after {:.1} s and went on with {tired:.1} m/s, and after {:.1} s it could charge again",
            seconds(ran_ms),
            seconds(rest_ms)
        ),
    )
}

fn turns_with_its_gait() -> Result<String, String> {
    let left = [0.0, 1.0, 0.0];
    let turned = |command: Command, run_up: f32| -> Result<f32, String> {
        let mut drive = mounted()?;
        drive.run(command, run_up);
        let from = heading(&drive.body()?.body);
        drive.run(turning(command, left), 1.0);
        Ok(heading(&drive.body()?.body) - from)
    };
    let stands = turned(Command::default(), 0.5)?;
    let trots = turned(ahead(1.0), 3.0)?;
    let charges = turned(holding(ahead(1.0), vehicle_buttons::BOOST), 2.7)?;
    check(
        (stands - 90.0).abs() < 2.0 && (trots - 60.0).abs() < 2.0 && (charges - 40.0).abs() < 2.0,
        format!(
            "{stands:.1} degrees in a second on the spot, {trots:.1} at a trot and {charges:.1} in a charge"
        ),
    )
}

fn stops_at_a_wall() -> Result<String, String> {
    let mut drive = mounted()?;
    // The wall is 300 m away. The bantha runs into it at a trot.
    drive.run(ahead(1.0), 80.0);
    let at = drive.body()?.body.pos.metres_f32()[0];
    let (pace, wants) = (drive.pace()?, drive.breath()?.speed);
    drive.run(ahead(-1.0), 2.0);
    let back = drive.body()?.body.pos.metres_f32()[0];
    check(
        WALL_M - at < 1.0 && WALL_M > at && pace < 0.2 && wants < 2.0 && at - back > 0.8,
        format!(
            "it stopped {:.2} m before the wall, wants {wants:.2} m/s and went back {:.2} m in 2 s",
            WALL_M - at,
            at - back
        ),
    )
}

fn gets_off() -> Result<String, String> {
    let mut drive = mounted()?;
    drive.run(ahead(1.0), 2.0);
    let press = Command {
        buttons: buttons::USE,
        ..Command::default()
    };
    drive.step(press, None);
    let seat = drive.seat()?;
    drive.run(Command::default(), 1.5);
    let (body, rider) = (drive.body()?.body, drive.character()?);
    let pace = drive.pace()?;
    let breath = drive.breath()?;
    let (at, bantha) = (soles(&rider), body.pos.metres_f32());
    check(
        seat.is_none()
            && rider.ground.is_some()
            && at[2].abs() < 0.02
            && pace < 0.05
            && !breath.steered
            && (at[1] - bantha[1]).abs() > 1.0,
        format!(
            "the rider stands {:.2} m beside its way, and the bantha goes {pace:.2} m/s without them",
            (at[1] - bantha[1]).abs()
        ),
    )
}

fn passenger() -> Result<String, String> {
    let mut drive = beside(factions::NEUTRAL)?;
    drive.enter(1);
    drive.seated(1)?;
    let from = drive.body()?.body.pos.metres_f32();
    drive.run(ahead(1.0), 2.0);
    let to = drive.body()?.body.pos.metres_f32();
    let went = length(std::array::from_fn(|axis| to[axis] - from[axis]));
    let steered = drive.breath()?.steered;
    check(
        went < 0.05 && !steered,
        format!("it went {:.1} cm, and nobody steers it", went * 100.0),
    )
}

/// The rider of a creature that dies is on foot again, and nobody gets on it.
fn dies() -> Result<String, String> {
    let mut drive = mounted()?;
    drive.run(ahead(1.0), 1.0);
    let allowed = CheatOrder::Policy(Rule::Host);
    drive.step(Command::default(), Some(Action::Cheat(allowed)));
    let who = Mark::Id(drive.craft);
    let order = CheatOrder::Kill { who };
    drive.step(Command::default(), Some(Action::Cheat(order)));
    drive.run(Command::default(), 1.5);
    let player = drive.player;
    let on = (drive.universe.craft(player)).and_then(|state| state.attached);
    let rider = drive.character()?;
    let seats = (drive.universe.craft(drive.craft)).and_then(|state| state.seats);
    drive.notices();
    drive.enter(0);
    let told = drive.notices();
    check(
        on.is_none()
            && rider.ground.is_some()
            && seats.is_none()
            && told.contains(&Notice::CannotUse),
        format!(
            "the rider is on the ground at {:.2} m, and was told {told:?} when they wanted to get on again",
            soles(&rider)[2]
        ),
    )
}

fn enemies() -> Result<String, String> {
    let mut drive = beside(factions::HOSTILE_1)?;
    drive.enter(0);
    let (seat, told) = (drive.seat()?, drive.notices());
    check(
        seat.is_none() && told.contains(&Notice::CannotUse),
        format!("the player is in {seat:?} and was told {told:?}"),
    )
}

/// A saved ride goes on in the same way as the ride that was not saved, and so
/// does a client that predicts it.
fn goes_on() -> Result<String, String> {
    let mut drive = mounted()?;
    let command = turning(holding(ahead(1.0), vehicle_buttons::BOOST), [0.0, 0.4, 0.0]);
    drive.run(command, 1.0);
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
    let ticks = 6 * TICKS_A_SECOND;
    for _ in 0..ticks {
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
                "the client has the bantha elsewhere in tick {}: {bodies:?}",
                drive.tick
            ));
        }
    }
    let tired = drive.breath()?.winded;
    check(
        tired,
        format!("the same for {ticks} ticks, until the bantha was out of breath"),
    )
}

fn wrong_records() -> Result<String, String> {
    let wrong = [
        (
            "walk]\nspeed_m_s = 2.0",
            "walk]\nspeed_m_s = 200.0",
            "speed_m_s",
        ),
        ("rest_s = 10.0", "rest_s = 0.0", "rest_s"),
        (
            "creatures = [\"Probe_Bantha\"]",
            "creatures = []",
            "creatures",
        ),
        (
            "trot]\nspeed_m_s = 4.0",
            "trot]\nspeed_m_s = 4.0\nstamina_s = -1.0",
            "stamina_s",
        ),
        (
            "kind = \"passenger\"",
            "kind = \"driver\"",
            "seats.passenger.kind",
        ),
    ];
    let mut told = Vec::new();
    for (from, to, field) in wrong {
        let text = RECORDS.replacen(from, to, 1);
        let ours = parse_record_toml(&text, "mounts.rec.toml")?;
        let records = vehicle_builtin::records()?.with(&[(OWNER.into(), ours)])?;
        match checked(&records) {
            Ok(_) => return Err(format!("`{to}` was accepted")),
            Err(problem) if problem.contains(field) && problem.contains(BANTHA) => {
                told.push(problem);
            }
            Err(problem) => return Err(format!("`{to}` gives another message: {problem}")),
        }
    }
    let twice = format!(
        "{RECORDS}\n[[records]]\nrecord = \"probe.mounts:mount/other\"\n{}",
        RECORDS
            .split_once("mount/bantha\"\n")
            .map_or("", |(_, fields)| fields)
    );
    let ours = parse_record_toml(&twice, "mounts.rec.toml")?;
    let records = vehicle_builtin::records()?.with(&[(OWNER.into(), ours)])?;
    let problem = match checked(&records) {
        Ok(_) => return Err("one creature has two records".into()),
        Err(problem) => problem,
    };
    check(
        problem.contains("probe_bantha"),
        format!(
            "{} mistakes have a message. The last one is: {problem}",
            told.len() + 1
        ),
    )
}

/// The probe group `mounts`.
pub fn probes() -> Checks {
    vec![
        ("the rider stays in the saddle", sits_on_its_back()),
        ("a bantha has the gaits of its record", gaits()),
        ("a charge takes the bantha's breath", stamina()),
        (
            "a bantha turns slower when it is faster",
            turns_with_its_gait(),
        ),
        ("a bantha stops at a wall", stops_at_a_wall()),
        ("the rider gets off a moving bantha", gets_off()),
        ("a passenger does not steer it", passenger()),
        ("the rider of a bantha that dies is on foot", dies()),
        ("nobody rides an enemy", enemies()),
        ("a loaded game and a client go on the same way", goes_on()),
        ("wrong records of mounts are named", wrong_records()),
    ]
}
