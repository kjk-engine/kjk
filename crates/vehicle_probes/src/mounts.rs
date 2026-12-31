//! Checks of creatures that characters ride. The creature and its record are a
//! mod's, and the simulation is the game's own.

use record::parse_record_toml;
use sim::action::{Action, CheatOrder, Mark};
use sim::cheats::Rule;
use sim::combat::Fighter;
use sim::combat::effects::{Lasting, Modifies};
use sim::combat::sheet::{Sheet, factions};
use sim::module::{ObjectData, Placement, Repute};
use sim::motion::AnimTable;
use sim::probe::{Checks, check};
use sim::target::{Choice, Spot, Stride, Walk};
use sim::{
    CampaignIntent, Command, Level, StepReason, TickInput, Universe, UniverseHead,
    UniverseLoadPolicy,
};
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

/// Another mod gives the bantha places for a saddle, a barding and saddlebags. The saddle makes
/// it faster, and the full bags are as heavy as the bantha.
const TACK: &str = r#"
schema = 1

[[records]]
record = "probe.mounts:mount/bantha"
[records.fields]
loadout = { saddle = "probe.tack:part/racing_saddle", body = "probe.tack:part/plates" }
[records.fields.hardpoints.saddle]
kinds = ["saddle"]
at = [0.2, 0.0, 2.1]
half = [0.5, 0.4, 0.1]
[records.fields.hardpoints.body]
kinds = ["barding"]
at = [0.0, 0.0, 1.4]
half = [1.6, 1.05, 0.6]
[records.fields.hardpoints.bags]
kinds = ["saddlebag"]
at = [-1.0, 0.0, 1.9]
half = [0.4, 1.1, 0.3]

[[records]]
record = "probe.tack:part/racing_saddle"
[records.fields]
name = "Racing saddle"
kind = "saddle"
tuning_deltas = { top_speed_mul = 1.25, turn_mul = 1.5 }

[[records]]
record = "probe.tack:part/plates"
[records.fields]
name = "Plates"
kind = "barding"

[[records]]
record = "probe.tack:part/full_bags"
[records.fields]
name = "Full saddlebags"
kind = "saddlebag"
mass_kg = 500.0

[[records]]
record = "probe.tack:loadout/pack_bantha"
[records.fields]
name = "Pack bantha"
vehicle = "probe.mounts:mount/bantha"
parts = { bags = "probe.tack:part/full_bags" }
"#;

const PACK_BANTHA: &str = "probe.tack:loadout/pack_bantha";

fn catalog() -> Result<VehicleCatalog, String> {
    let ours = parse_record_toml(RECORDS, "mounts.rec.toml")?;
    checked(&vehicle_builtin::records()?.with(&[(OWNER.into(), ours)])?)
}

/// The same with the records `tack` of another mod.
fn with_tack(tack: &str) -> Result<VehicleCatalog, String> {
    let ours = parse_record_toml(RECORDS, "mounts.rec.toml")?;
    let theirs = parse_record_toml(tack, "tack.rec.toml")?;
    let both = [(OWNER.into(), ours), ("probe.tack".into(), theirs)];
    checked(&vehicle_builtin::records()?.with(&both)?)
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
    beside_one(faction, catalog()?)
}

/// The same with the vehicles and the creatures of `catalog`.
fn beside_one(faction: u8, catalog: VehicleCatalog) -> Result<Drive, String> {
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
    .with_vehicles(Arc::new(catalog));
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

/// The player in the first seat of a bantha with a saddle and a barding.
fn saddled() -> Result<Drive, String> {
    let mut drive = beside_one(factions::NEUTRAL, with_tack(TACK)?)?;
    drive.enter(0);
    drive.seated(0)?;
    Ok(drive)
}

/// The parts of the bantha, each with its hardpoint and its number.
fn parts_of(drive: &mut Drive) -> Result<Vec<(InternId, InternId, u64)>, String> {
    let state = drive.universe.craft(drive.craft).ok_or("no bantha")?;
    let systems = state.systems.ok_or("the bantha has no parts")?;
    Ok((systems.parts.iter())
        .map(|part| (part.hardpoint, part.part, part.instance.0))
        .collect())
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

/// The saddle makes the trot faster and the turns quicker. After the player put full bags in
/// the place of the saddle, the bantha trots as without one and needs longer to get there.
fn tack() -> Result<String, String> {
    let mut drive = saddled()?;
    let new = parts_of(&mut drive)?;
    let after_1_s = |drive: &mut Drive| -> Result<f32, String> {
        drive.run(Command::default(), 3.0);
        drive.run(ahead(1.0), 1.0);
        Ok(drive.breath()?.speed)
    };
    let quick = after_1_s(&mut drive)?;
    drive.run(ahead(1.0), 3.0);
    let trot = drive.pace()?;
    let from = heading(&drive.body()?.body);
    drive.run(turning(ahead(1.0), [0.0, 1.0, 0.0]), 1.0);
    let turned = heading(&drive.body()?.body) - from;
    let allowed = CheatOrder::Policy(Rule::Host);
    drive.step(Command::default(), Some(Action::Cheat(allowed)));
    let order = CheatOrder::Refit(InternId::of(PACK_BANTHA));
    drive.step(Command::default(), Some(Action::Cheat(order)));
    let packed = parts_of(&mut drive)?;
    let slow = after_1_s(&mut drive)?;
    drive.run(ahead(1.0), 3.0);
    let pack_trot = drive.pace()?;
    let names = |parts: &[(InternId, InternId, u64)]| -> Vec<InternId> {
        parts.iter().map(|(_, part, _)| *part).collect()
    };
    let mut first = names(&new);
    first.sort_unstable();
    let mut wanted =
        ["racing_saddle", "plates"].map(|name| InternId::of(&format!("probe.tack:part/{name}")));
    wanted.sort_unstable();
    let has_numbers = new.iter().chain(&packed).all(|(_, _, number)| *number != 0);
    check(
        first == wanted
            && names(&packed) == [InternId::of("probe.tack:part/full_bags")]
            && has_numbers
            && (quick - 3.0).abs() < 0.1
            && (trot - 5.0).abs() < 0.1
            && (turned - 90.0).abs() < 2.0
            && (slow - 1.5).abs() < 0.1
            && (pack_trot - 4.0).abs() < 0.1,
        format!(
            "with the saddle it trots {trot:.2} m/s, turns {turned:.1} degrees in a second and has {quick:.2} m/s after 1 s. With full bags it trots {pack_trot:.2} m/s and has {slow:.2} m/s after 1 s"
        ),
    )
}

/// A dead bantha keeps its saddle, and nobody makes a vehicle of a bantha with the console.
fn tack_stays() -> Result<String, String> {
    let mut drive = saddled()?;
    let before = parts_of(&mut drive)?;
    let is_vehicle = [BANTHA, PACK_BANTHA]
        .map(|name| drive.level.vehicles().named(InternId::of(name)).is_some());
    let allowed = CheatOrder::Policy(Rule::Host);
    drive.step(Command::default(), Some(Action::Cheat(allowed)));
    let who = Mark::Id(drive.craft);
    drive.step(
        Command::default(),
        Some(Action::Cheat(CheatOrder::Kill { who })),
    );
    drive.run(Command::default(), 1.5);
    let after = parts_of(&mut drive)?;
    let state = drive.universe.craft(drive.craft).ok_or("no bantha")?;
    check(
        before == after && state.seats.is_none() && is_vehicle == [false; 2],
        format!(
            "after its death the bantha has {} parts and no seats, and the console makes no vehicle of it",
            after.len()
        ),
    )
}

/// A record of a bantha that wears full bags and a racing saddle.
const SADDLED_PACK: &str = r#"
[[records]]
record = "probe.tack:loadout/saddled_pack"
[records.fields]
name = "Pack bantha with a saddle"
vehicle = "probe.mounts:mount/bantha"
parts = { saddle = "probe.tack:part/racing_saddle", bags = "probe.tack:part/full_bags" }
"#;

/// The mod takes the place for a saddle out of its record. A bantha of a saved game keeps the parts
/// that the player chose. It keeps the saddle too, which is back in its place when the record has
/// the place again. This is the rule of all vehicles.
fn tack_of_an_older_record() -> Result<String, String> {
    let first = format!("{TACK}{SADDLED_PACK}");
    let (before, place) = TACK
        .split_once("[records.fields.hardpoints.saddle]")
        .ok_or("no saddle")?;
    let (_, after) = place
        .split_once("[records.fields.hardpoints.body]")
        .ok_or("no body")?;
    let second = format!("{before}[records.fields.hardpoints.body]{after}");
    let second = second.replacen("saddle = \"probe.tack:part/racing_saddle\", ", "", 1);

    let mut drive = beside_one(factions::NEUTRAL, with_tack(&first)?)?;
    drive.enter(0);
    drive.seated(0)?;
    let allowed = CheatOrder::Policy(Rule::Host);
    drive.step(Command::default(), Some(Action::Cheat(allowed)));
    let order = CheatOrder::Refit(InternId::of("probe.tack:loadout/saddled_pack"));
    drive.step(Command::default(), Some(Action::Cheat(order)));
    let chosen = parts_of(&mut drive)?;
    let mut load = |tack: &str| -> Result<(Vec<_>, f32), String> {
        drive.level = (drive.level.clone()).with_vehicles(Arc::new(with_tack(tack)?));
        orders::reload(&mut drive)?;
        drive.run(Command::default(), 0.1);
        let parts = parts_of(&mut drive)?;
        drive.run(ahead(1.0), 8.0);
        let trot = drive.pace()?;
        drive.run(Command::default(), 3.0);
        Ok((parts, trot))
    };
    let (without, _) = load(&second)?;
    let (again, trot) = load(&first)?;
    check(
        chosen.len() == 2 && without == chosen && again == chosen && (trot - 5.0).abs() < 0.1,
        format!(
            "the bantha has {} parts of the player, {} without a place for its saddle, and {} with the place again, where it trots {trot:.2} m/s",
            chosen.len(),
            without.len(),
            again.len()
        ),
    )
}

/// A project lets characters reach only 1 m far. "Ride" at the crosshair then walks closer to the
/// bantha before the player gets on.
fn walks_to_its_back() -> Result<String, String> {
    let mut drive = beside(factions::NEUTRAL)?;
    let book = drive.change_rules(|book| book.vehicles.seats.reach_m = 1.0)?;
    let level = drive.level.clone();
    let choice = Choice::Ride { seat: 0 };
    let ways = |_: u32| sim::ObjectState::default();
    let mut walk: Option<Walk> = None;
    let from = soles(&drive.character()?);
    for _ in 0..5 * TICKS_A_SECOND {
        let (now, player) = (drive.snapshot()?, drive.character()?);
        let bantha = now.get(drive.craft).ok_or("no bantha")?;
        let sim::Kind::Object(kind, index) = bantha.kind else {
            return Err("the bantha is no object".into());
        };
        let feet = bantha.player.as_ref().map(soles).ok_or("no body")?;
        let target = (index, kind);
        let spot = Spot::in_snapshot_with_rules(&level, &now, target, choice, feet, &player, &book);
        if walk.is_none() && Walk::near_on_level(&level, &player, spot, &book) {
            break;
        }
        let walk = walk.get_or_insert_with(|| {
            Walk::new(&level, &ways, &player, index, spot, choice, now.time_ms)
        });
        let stride =
            walk.stride_with_rules(&level, &ways, &player, spot, now.time_ms, &book, false);
        match stride {
            Stride::Steer(command) => drive.step(command, None),
            Stride::Arrived => break,
            Stride::Unreachable => return Err("the walk does not get there".into()),
        };
    }
    let to = soles(&drive.character()?);
    drive.enter(0);
    let told = drive.notices();
    drive
        .seated(0)
        .map_err(|error| format!("{error}, who was told {told:?}"))?;
    let way = length(std::array::from_fn(|axis| to[axis] - from[axis]));
    Ok(format!("the player walks {way:.2} m and gets on"))
}

/// A saddle that does not fit is named, and so is a place that a creature cannot have.
fn wrong_tack() -> Result<String, String> {
    let wrong = [
        (
            "saddle = \"probe.tack:part/racing_saddle\"",
            "saddle = \"probe.tack:part/plates\"",
            "loadout.saddle",
        ),
        (
            "kinds = [\"saddlebag\"]",
            "kinds = [\"weapon\"]",
            "hardpoints.bags.kinds",
        ),
    ];
    let mut told = Vec::new();
    for (from, to, field) in wrong {
        match with_tack(&TACK.replacen(from, to, 1)) {
            Ok(_) => return Err(format!("`{to}` was accepted")),
            Err(problem) if problem.contains(field) && problem.contains(BANTHA) => {
                told.push(problem);
            }
            Err(problem) => return Err(format!("`{to}` gives another message: {problem}")),
        }
    }
    Ok(told.join(" "))
}

/// A saved ride goes on in the same way as the ride that was not saved, and so
/// does a client that predicts it.
fn goes_on() -> Result<String, String> {
    goes_on_with(mounted()?)
}

/// The same for a ride from here on.
fn goes_on_with(mut drive: Drive) -> Result<String, String> {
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

/// Changes the bantha as a Force power does.
fn enchant(drive: &mut Drive, change: impl FnOnce(&mut Fighter, u64)) -> Result<(), String> {
    let bantha = drive.craft;
    let cell = (drive.universe.cell_mut(CELL)).ok_or("no cell")?;
    let changed = cell.sim_mut().change(|snapshot| {
        let now = snapshot.time_ms;
        let mut all = snapshot.entities.iter_mut();
        let own = all.find(|own| own.id == bantha);
        if let Some(fighter) = own.and_then(|own| own.fighter.as_mut()) {
            change(fighter, now);
        }
    });
    changed.map(|_| ()).map_err(|error| format!("{error:?}"))
}

/// What a Force power changes about a creature. The number is the time of the cell.
type Change = Box<dyn FnOnce(&mut Fighter, u64)>;

/// Powers that slow the bantha down, speed it up or hold it change the ride while they last. A
/// client that predicts the ride has the bantha in the same place in every tick.
fn powers() -> Result<String, String> {
    const LASTS_MS: u64 = 3_000;
    let paced = |percent: i16| {
        move |fighter: &mut Fighter, now: u64| {
            let effect = Lasting {
                modifies: Modifies::Speed,
                amount: percent,
                until: now + LASTS_MS,
                at: now,
                ..Lasting::BLANK
            };
            fighter.effects.add(effect, now);
        }
    };
    let slow = |fighter: &mut Fighter, now: u64| fighter.effects.slowed = (2, now + LASTS_MS);
    let stun = |fighter: &mut Fighter, now: u64| fighter.force.stunned_until = now + LASTS_MS;
    let times = rules::force_effects::slow::MOVEMENT;
    let all: [(&str, Change, f32); 4] = [
        ("30% slower", Box::new(paced(-30)), 0.7),
        ("40% faster", Box::new(paced(40)), 1.4),
        ("slowed down", Box::new(slow), times),
        ("stunned", Box::new(stun), 0.0),
    ];
    let mut said = Vec::new();
    for (name, change, times) in all {
        let mut drive = mounted()?;
        let command = turning(ahead(1.0), [0.0, 0.3, 0.0]);
        drive.run(command, 3.0);
        enchant(&mut drive, change)?;
        let head = drive.universe.to_head().encode();
        let head = UniverseHead::decode(&head).map_err(|error| error.to_string())?;
        let level = drive.level.clone();
        let loaded = Universe::from_head(&head, |_| level.clone(), UniverseLoadPolicy::default());
        let mut client = loaded.map_err(|error| error.to_string())?.universe;
        let mut input = TickInput::default();
        input.insert(PLAYER, command);
        let mut pace = [0.0; 2];
        let mut headings = [0.0; 2];
        for tick in 0..5 * TICKS_A_SECOND {
            drive.step(command, None);
            client.step(drive.tick, &input, TICK_MS, StepReason::Predict);
            let bodies = [&mut drive.universe, &mut client]
                .map(|universe| universe.craft(drive.craft).and_then(|craft| craft.body));
            if bodies[0] != bodies[1] {
                return Err(format!(
                    "{name}: the client has the bantha elsewhere {tick} ticks later: {bodies:?}"
                ));
            }
            if tick == TICKS_A_SECOND {
                headings[0] = heading(&drive.body()?.body);
            }
            if tick == 2 * TICKS_A_SECOND {
                headings[1] = heading(&drive.body()?.body);
                pace[0] = drive.pace()?;
            }
        }
        pace[1] = drive.pace()?;
        let turned = (headings[1] - headings[0]).abs();
        let is_right = (pace[0] - 4.0 * times).abs() < 0.12 && (pace[1] - 4.0).abs() < 0.12;
        if !is_right || (turned < 0.5) != (times == 0.0) {
            return Err(format!(
                "{name}: it trots with {pace:?} m/s during the effect and after it, and turns {turned:.1} degrees in a second of the effect"
            ));
        }
        said.push(format!("{name}: {:.2} m/s", pace[0]));
    }
    Ok(format!(
        "a trot of 4 m/s, {}, and 4 m/s again after it, the same on a client",
        said.join(", ")
    ))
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

/// The number and the riders of every creature with seats in `snapshot`.
fn saddles(snapshot: &Snapshot) -> Vec<(SimId, Vec<Option<SimId>>)> {
    let bantha = InternId::of(BANTHA);
    (snapshot.crafts.iter())
        .filter(|(_, state)| state.body.is_some_and(|body| body.class == bantha))
        .map(|(id, state)| {
            let seats = state.seats.iter().flat_map(|seats| &seats.0);
            (*id, seats.map(|seat| seat.occupant).collect())
        })
        .collect()
}

/// How far `rider` is from the first seat of the only bantha in `snapshot`, in metres.
fn off_saddle(snapshot: &Snapshot, rider: SimId) -> Result<f32, String> {
    let body = (snapshot.crafts.iter()).find_map(|(_, state)| state.body);
    let seat = body.ok_or("no bantha is here")?.body.point([0.2, 0.0, 2.2]);
    let one = snapshot.entities.iter().find(|entity| entity.id == rider);
    let at = one.and_then(|one| one.player).ok_or("no rider is here")?;
    Ok(length(std::array::from_fn(|axis| {
        at.origin[axis] * UNIT - seat[axis] as f32
    })))
}

/// The area `name` with the creatures `placed`. Every area knows the template of the bantha.
fn area(name: &str, placed: Vec<ObjectData>) -> Result<Level, String> {
    let mut module = empty_module()?;
    module.name = name.into();
    module.repute = Repute::at_war([factions::PLAYER, factions::HOSTILE_1]);
    (module.placements).extend(placed.into_iter().map(Placement::Own));
    let template = (
        "probe_bantha".to_string(),
        Arc::new(creature(factions::NEUTRAL)),
    );
    let library = sim::probe::library_of([], sim::inventory::Catalog::default())
        .with_creatures([template].into());
    Ok(
        Level::new(name, Arc::new(ground()), Arc::new(AnimTable::stand_in()))
            .with_stage_plugins(Vec::new())
            .with_module(module)
            .with_scripts(library)
            .with_vehicles(Arc::new(catalog()?)),
    )
}

/// The bantha comes along when its rider goes to another area, as in the games. A bantha that
/// nobody rides stays in its area.
fn comes_along() -> Result<String, String> {
    let home = area("home", vec![creature(factions::NEUTRAL)])?;
    let away = area("away", Vec::new())?;
    let error = |error: sim::InstallError| error.to_string();
    let start = Level::arena().with_stage_plugins(Vec::new());
    let mut world = SimWorld::new(WorldConfig::one_seat(), start).map_err(error)?;
    let mut tick = 0;
    let mut run = |world: &mut SimWorld, command: Command, action: Option<Action>, ticks: u32| {
        for nth in 0..ticks {
            tick += 1;
            let mut input = TickInput::default();
            input.insert(PLAYER, command);
            if let Some(action) = action.clone().filter(|_| nth == 0) {
                input.act(PLAYER, action);
            }
            sim::step(world, tick, &input, TICK_MS, StepReason::Authority);
        }
        world.snapshot()
    };
    let still = Command::default();
    world.install(home.clone(), None).map_err(error)?;
    let first = run(&mut world, still, None, 2);
    let [(bantha, _)] = saddles(&first)[..] else {
        return Err(format!(
            "the first area has the banthas {:?}",
            saddles(&first)
        ));
    };
    let rider = first.body(PLAYER).ok_or("no player")?.id;
    let sits = Action::EnterSeat {
        vehicle: bantha,
        seat: 0,
    };
    run(&mut world, still, Some(sits), 250);
    let there = world.install(away.clone(), None).map_err(error)?;
    let mounted = vec![(bantha, vec![Some(rider), None])];
    let (arrived, off) = (saddles(&there), off_saddle(&there, rider)?);
    let read = Snapshot::decode(&there.encode()).map_err(|error| error.to_string())?;
    let at = |snapshot: &Snapshot| {
        let body = (snapshot.crafts.iter()).find_map(|(_, state)| state.body);
        body.map_or([0.0; 3], |body| body.body.pos.metres_f32())
    };
    let rode = run(&mut world, ahead(1.0), None, 250);
    let way = sim_core::math::sub(at(&rode), at(&there));
    // The rider gets off, and the bantha stays there.
    let press = Command {
        buttons: buttons::USE,
        ..still
    };
    run(&mut world, press, None, 1);
    let left = saddles(&run(&mut world, still, None, 125));
    world.install(home, None).map_err(error)?;
    let without = saddles(&run(&mut world, still, None, 2));
    world.install(away, None).map_err(error)?;
    let again = saddles(&run(&mut world, still, None, 2));
    let alone = vec![(bantha, vec![None, None])];
    check(
        arrived == mounted
            && off < 0.001
            && read == there
            && length(way) > 2.0
            && left == alone
            && without.is_empty()
            && again == alone,
        format!(
            "in the other area the bantha has the riders {arrived:?}, and the rider is {:.2} mm from the seat. They ride on for {:.1} m. After the rider got off and went back, the first area has the banthas {without:?} and the other one {again:?}",
            1_000.0 * off,
            length(way)
        ),
    )
}

/// The same while several areas run. Two players ride the bantha, and both sit on it again.
fn comes_along_in_a_universe() -> Result<String, String> {
    const AWAY: CellId = CellId(7);
    let home = area("home", vec![creature(factions::NEUTRAL)])?;
    let mut drive = Drive::with_seats(home, false, 2)?;
    let universe = &mut drive.universe;
    universe.set_moves_players(true);
    let config = WorldConfig {
        seats: 2,
        ..WorldConfig::one_seat()
    };
    let frame = CellFrame::at_mm(AWAY, [500_000, 0, 0]);
    universe.activate_cell(AWAY, frame, area("away", Vec::new())?, config)?;
    drive.step(Command::default(), None);
    let before = drive.snapshot()?;
    let [(bantha, _)] = saddles(&before)[..] else {
        return Err(format!(
            "the first area has the banthas {:?}",
            saddles(&before)
        ));
    };
    let mut riders = Vec::new();
    for seat in [Seat(0), Seat(1)] {
        riders.push(Some(before.body(seat).ok_or("a player is missing")?.id));
        let mut input = TickInput::default();
        let place = Action::EnterSeat {
            vehicle: bantha,
            seat: seat.0,
        };
        input.act(seat, place);
        drive.tick(&input);
    }
    drive.run(Command::default(), 2.0);
    let mounted = saddles(&drive.snapshot()?);
    let request = CampaignIntent::RequestStartNewModule {
        module: "away".into(),
        entry: None,
    };
    if !drive.universe.queue_cell_intent(CELL, request) {
        return Err("the universe does not take the request".into());
    }
    drive.universe.flush_pending_intents();
    drive.run(Command::default(), 0.1);
    let left = saddles(&drive.snapshot()?);
    let there = drive
        .universe
        .cell_mut(AWAY)
        .ok_or("the other area is gone")?;
    let there = there.snapshot();
    let arrived = saddles(&there);
    let off = off_saddle(&there, riders[0].ok_or("no rider")?)?;
    let both = vec![(bantha, riders)];
    check(
        mounted == both && left.is_empty() && arrived == both && off < 0.001,
        format!(
            "the bantha has the riders {mounted:?}. After the change of the area it has {arrived:?} in the other one, and the first rider is {:.2} mm from the seat. The first area still has {left:?}",
            1_000.0 * off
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
        ("Force powers change the ride", powers()),
        ("a saddle and full bags change the ride", tack()),
        ("a dead bantha keeps its saddle", tack_stays()),
        (
            "a bantha keeps the parts that its record has no place for",
            tack_of_an_older_record(),
        ),
        (
            "a walk to a bantha ends where the player can get on",
            walks_to_its_back(),
        ),
        (
            "a ride with a saddle goes on the same way",
            saddled().and_then(goes_on_with),
        ),
        ("a wrong saddle is named", wrong_tack()),
        ("a bantha comes along into another area", comes_along()),
        (
            "a bantha with two riders goes to another area",
            comes_along_in_a_universe(),
        ),
        ("wrong records of mounts are named", wrong_records()),
    ]
}
