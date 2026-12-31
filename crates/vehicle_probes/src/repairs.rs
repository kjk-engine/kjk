//! Checks of crews: how well companions aim, and how the parts of a ship are repaired in
//! flight, by hand and at a station.

use std::sync::Arc;

use collision::BoxWorld;
use record::parse_record_toml;
use sim::combat::sheet::{Ability, Sheet, factions, skills};
use sim::module::{ObjectData, Placement};
use sim::motion::AnimTable;
use sim::probe::{Checks, check};
use sim::{
    Command, Level, LevelCraft, StepReason, TickInput, Universe, UniverseHead, UniverseLoadPolicy,
};
use sim_core::{InternId, SimId};
use sim_world::craft::{AttachSlot, Attached, CraftState, CraftSystems, RigidState};
use sim_world::input::buttons;
use universe_host::probes::rig::change_world;
use vehicle_api::VehicleCatalog;

use crate::docks::{ABOARD, GAP_M, Voyage};
use crate::guns::Fight;
use crate::helm::FRIGATE;
use crate::parts::change_of;
use crate::turrets::{FREIGHTER, aboard_of, enemy};
use crate::{
    BIKE, CELL, Drive, PLAYER, TICK_MS, TICKS_A_SECOND, ahead, checked, ground, level_on, vehicles,
};

/// The seats of the freighter.
const PILOT: u8 = 0;
const TOP: usize = 2;
const ENGINEER: u8 = 4;

/// A crew can repair a part up to so many thousandths.
const MOST: u16 = 750;

/// A player who holds the use key.
fn repairing() -> Command {
    Command {
        buttons: buttons::USE_HELD,
        ..Command::default()
    }
}

/// The vehicles that come with kjk, with the changes of the records in `text`.
fn changed(text: &str) -> Result<VehicleCatalog, String> {
    let own = parse_record_toml(text, "repairs.rec.toml")?;
    checked(&vehicle_builtin::records()?.with(&[("probe.repairs".to_string(), own)])?)
}

/// A freighter in open space with the player in the seat `seat`.
pub(crate) fn freighter(catalog: VehicleCatalog, seat: u8) -> Result<Fight, String> {
    aboard_of(Drive::on_foot(BoxWorld::new(), catalog, true)?, seat, 0.0)
}

/// Gives the parts in some hardpoints of the player's ship so many thousandths of their
/// strength.
pub(crate) fn damage(fight: &mut Fight, parts: &[(&str, u16)]) -> Result<(), String> {
    let own = fight.drive.craft;
    change_of(fight, own, |systems| set(systems, parts))
}

fn set(systems: &mut CraftSystems, parts: &[(&str, u16)]) {
    for (at, integrity) in parts {
        let id = InternId::of(at);
        for part in &mut systems.parts {
            if part.hardpoint == id {
                part.integrity = *integrity;
            }
        }
    }
}

fn strength(systems: &CraftSystems, at: &str) -> Result<u16, String> {
    let id = InternId::of(at);
    (systems.parts.iter())
        .find(|part| part.hardpoint == id)
        .map(|part| part.integrity)
        .ok_or_else(|| format!("there is nothing in {at}"))
}

pub(crate) fn strengths<const COUNT: usize>(
    fight: &mut Fight,
    at: [&str; COUNT],
) -> Result<[u16; COUNT], String> {
    let own = fight.drive.craft;
    let systems = fight.systems(own)?;
    let mut found = [0; COUNT];
    for (found, at) in found.iter_mut().zip(at) {
        *found = strength(&systems, at)?;
    }
    Ok(found)
}

/// Changes the sheet of the player.
pub(crate) fn train(drive: &mut Drive, change: impl FnOnce(&mut Sheet)) -> Result<(), String> {
    let player = drive.player;
    let mut is_there = false;
    change_world(&mut drive.universe, CELL, |world| {
        let own = world.entities.iter_mut().find(|one| one.id == player);
        if let Some(own) = own {
            let mut sheet = own.sheet.unwrap_or_else(Sheet::commoner);
            change(&mut sheet);
            own.sheet = Some(sheet);
            is_there = true;
        }
    });
    is_there
        .then_some(())
        .ok_or("the player has no sheet".into())
}

/// A sheet with so many points of Repair, two of which are the Intelligence modifier.
fn engineer(sheet: &mut Sheet, points: i32) {
    // Two of the points come from the character's Intelligence when there are that many.
    let bonus = if points >= 2 { 2 } else { 0 };
    sheet.abilities[Ability::Intelligence as usize] = 10 + 2 * bonus as u8;
    sheet.skills[skills::REPAIR] = (points - bonus) as _;
}

/// The engineer repairs the worst part first and stops at the limit. Somebody with more
/// points of Repair is faster, and nobody in the seat repairs nothing.
fn works_on_the_worst() -> Result<String, String> {
    const PARTS: [&str; 2] = ["engine", "shield"];
    let begin = |seat: u8, points: Option<i32>| -> Result<Fight, String> {
        let mut fight = freighter(vehicles()?, seat)?;
        if let Some(points) = points {
            train(&mut fight.drive, |sheet| engineer(sheet, points))?;
        }
        damage(&mut fight, &[("engine", 0), ("shield", 300)])?;
        Ok(fight)
    };
    let mut untrained = begin(ENGINEER, Some(0))?;
    untrained.wait(10.0);
    let slow = strengths(&mut untrained, PARTS)?;
    let mut trained = begin(ENGINEER, Some(12))?;
    trained.wait(5.0);
    let fast = strengths(&mut trained, PARTS)?;
    trained.wait(40.0);
    let end = strengths(&mut trained, PARTS)?;
    let mut nobody = begin(PILOT, None)?;
    nobody.wait(5.0);
    let none = strengths(&mut nobody, PARTS)?;
    check(
        slow == [100, 300]
            && (169..=171).contains(&fast[0])
            && fast[1] == 300
            && end == [MOST; 2]
            && none == [0, 300],
        format!(
            "without the skill the engine had {}‰ after 10 s, and with 12 points {}‰ after 5 s. In the end the engine had {}‰ and the shield generator {}‰. With nobody in the seat they had {none:?}",
            slow[0], fast[0], end[0], end[1]
        ),
    )
}

/// A crew member without a body works in the empty seat of an engineer.
fn works_without_a_body() -> Result<String, String> {
    let catalog = changed(
        r#"
schema = 1

[[records]]
record = "kjk.vehicles:vehicle/freighter"
[records.fields.seats.engineer]
crew_skill = 5
"#,
    )?;
    let mut fight = freighter(catalog, PILOT)?;
    damage(&mut fight, &[("engine", 100)])?;
    fight.wait(10.0);
    let [engine] = strengths(&mut fight, ["engine"])?;
    check(
        engine == 300,
        format!("the engine went from 100‰ to {engine}‰ in 10 s with 5 points of Repair"),
    )
}

/// A bike with a part that somebody next to it can repair.
const WORKSHOP: &str = r#"
schema = 1

[[records]]
record = "probe.repairs:part/booster"
[records.fields]
name = "Booster"
kind = "booster"

[[records]]
record = "kjk.vehicles:vehicle/speeder_bike"
[records.fields.hardpoints.booster]
repair_at = [0.0, -1.2, -0.9]
[records.fields.loadout]
booster = "probe.repairs:part/booster"
"#;

/// A character next to a bike repairs it while the key is held, and not from too far
/// away.
fn repairs_from_outside() -> Result<String, String> {
    let drive = Drive::with(BIKE, [0.0, 2.0, 0.9], false, (ground(), changed(WORKSHOP)?))?;
    let mut fight = Fight { drive };
    damage(&mut fight, &[("booster", 0)])?;
    fight.wait(2.0);
    let [before] = strengths(&mut fight, ["booster"])?;
    fight.drive.run(repairing(), 5.0);
    let [near] = strengths(&mut fight, ["booster"])?;
    fight.drive.run(ahead(-1.0), 1.0);
    fight.wait(0.5);
    let [walked] = strengths(&mut fight, ["booster"])?;
    fight.drive.run(repairing(), 2.0);
    let [far] = strengths(&mut fight, ["booster"])?;
    check(
        before == 0 && near == 50 && walked == near && far == near,
        format!(
            "the booster had {before}‰ without the key, {near}‰ after 5 s with it, and {far}‰ after 2 s more from too far away"
        ),
    )
}

/// A player stands up in flight, walks to the reactor inside of the ship and repairs it.
/// The ship is in another cell.
fn repairs_from_inside() -> Result<String, String> {
    let drive = Drive::on_foot(BoxWorld::new(), vehicles()?, true)?;
    let mut voyage = Voyage::from_drive(drive, GAP_M, 0.0)?.with_insides()?;
    let ship = voyage.drive.craft;
    let reactor = |voyage: &mut Voyage| -> Result<[u16; 2], String> {
        let systems = (voyage.drive.universe.craft(ship))
            .and_then(|craft| craft.systems)
            .ok_or("the ship is gone")?;
        Ok([
            strength(&systems, "reactor")?,
            strength(&systems, "engine_left")?,
        ])
    };
    let cell = voyage.drive.universe.cell_mut(CELL).ok_or("no cell")?;
    cell.sim_mut().change_craft(ship, |craft| {
        if let Some(systems) = &mut craft.systems {
            set(systems, &[("reactor", 200), ("engine_left", 0)]);
        }
    });
    let stands = Command {
        buttons: buttons::USE,
        ..Command::default()
    };
    voyage.drive.step(stands, None);
    voyage.stands_in(ABOARD)?;
    // It is too far from the seat to the reactor.
    voyage.drive.run(repairing(), 1.0);
    let start = reactor(&mut voyage)?;
    voyage.walk([-0.3, 0.8])?;
    voyage.stands_in(ABOARD)?;
    voyage.drive.run(repairing(), 10.0);
    let after = reactor(&mut voyage)?;
    voyage.drive.run(Command::default(), 1.0);
    let rests = reactor(&mut voyage)?;
    voyage.walk([-6.2, 1.5])?;
    voyage.drive.run(repairing(), 100.0);
    let end = reactor(&mut voyage)?;
    check(
        start == [200, 0] && after == [300, 0] && rests == after && end == [300, MOST],
        format!(
            "the reactor went from {}‰ to {}‰ in 10 s, and the engine from 0‰ to {}‰ after that",
            start[0], after[0], end[1]
        ),
    )
}

/// The workshop of a station repairs a docked ship, its hull too.
fn station_repairs_all() -> Result<String, String> {
    let drive = Drive::on_foot(BoxWorld::new(), vehicles()?, true)?;
    let mut voyage = Voyage::from_drive(drive, GAP_M, 0.0)?;
    let (ship, station) = (voyage.drive.craft, voyage.station);
    let cell = voyage.drive.universe.cell_mut(CELL).ok_or("no cell")?;
    cell.sim_mut().change_craft(ship, |craft| {
        if let Some(systems) = &mut craft.systems {
            set(systems, &[("engine_left", 0), ("shield", 800)]);
            systems.hull = 900;
        }
    });
    let state = |voyage: &mut Voyage| -> Result<(i32, [u16; 2]), String> {
        let systems = (voyage.drive.universe.craft(ship))
            .and_then(|craft| craft.systems)
            .ok_or("the ship is gone")?;
        let parts = [
            strength(&systems, "engine_left")?,
            strength(&systems, "shield")?,
        ];
        Ok((systems.hull, parts))
    };
    voyage.drive.run(Command::default(), 2.0);
    let before = state(&mut voyage)?;
    voyage.dock()?;
    voyage.drive.run(Command::default(), 10.0);
    let half = state(&mut voyage)?;
    voyage.drive.run(Command::default(), 31.0);
    let end = state(&mut voyage)?;
    let hub = (voyage.drive.universe.craft(station)).and_then(|craft| craft.systems);
    check(
        before == (900, [0, 800])
            && (1_350..1_800).contains(&half.0)
            && half.1[1] == 1_000
            && (250..1_000).contains(&half.1[0])
            && end == (1_800, [1_000; 2])
            && hub.is_some_and(|hub| hub.hull == 60_000),
        format!(
            "10 s after docking the hull had {} points and the engine {}‰, and after 41 s {} points and {}‰",
            half.0, half.1[0], end.0, end.1[0]
        ),
    )
}

/// A courier with as many hull points as a record can give it.
const STRONGEST: &str = r#"
schema = 1

[[records]]
record = "kjk.vehicles:vehicle/courier"
[records.fields]
hull_points = 2147483647
"#;

/// The workshop of a station repairs a ship with the most hull points of all. It never takes
/// points away.
fn station_repairs_the_strongest() -> Result<String, String> {
    let drive = Drive::on_foot(BoxWorld::new(), changed(STRONGEST)?, true)?;
    let mut voyage = Voyage::from_drive(drive, GAP_M, 0.0)?;
    let ship = voyage.drive.craft;
    let cell = voyage.drive.universe.cell_mut(CELL).ok_or("no cell")?;
    cell.sim_mut().change_craft(ship, |craft| {
        if let Some(systems) = &mut craft.systems {
            systems.hull = i32::MAX - 1_000;
        }
    });
    voyage.dock()?;
    voyage.drive.run(Command::default(), 2.0);
    let systems = (voyage.drive.universe.craft(ship)).and_then(|craft| craft.systems);
    let hull = systems.ok_or("the ship is gone")?.hull;
    check(
        hull == i32::MAX,
        format!("the ship lacked 1000 hull points, and 2 s after docking it has {hull}"),
    )
}

/// A creature that is good at a turret: a Dexterity modifier of 4 and 6 ranks in
/// Awareness.
fn gunner() -> ObjectData {
    let mut sheet = Sheet {
        faction: factions::NEUTRAL,
        ..Sheet::commoner()
    };
    sheet.abilities[Ability::Dexterity as usize] = 18;
    sheet.skills[skills::AWARENESS] = 6;
    ObjectData {
        sheet: Some(sheet),
        faction: factions::NEUTRAL,
        ..ObjectData::unknown("probe_gunner", [0.0, 30.0, 0.0], 0.0)
    }
}

/// A level in open space with one creature in it.
pub(crate) fn with_gunner() -> Result<Drive, String> {
    let mut module = crate::empty_module()?;
    module.placements.push(Placement::Own(gunner()));
    let library = sim::probe::library_of([], sim::inventory::Catalog::default());
    let level = Level::new(
        "void",
        Arc::new(BoxWorld::new()),
        Arc::new(AnimTable::stand_in()),
    )
    .with_stage_plugins(Vec::new())
    .with_module(module)
    .with_scripts(library)
    .with_vehicles(Arc::new(vehicles()?));
    Drive::in_level(level, true)
}

/// Puts the only creature of the level into the seat `seat` of the freighter.
pub(crate) fn sit_down(fight: &mut Fight, seat: u8) -> Result<SimId, String> {
    let (own, player) = (fight.drive.craft, fight.drive.player);
    let now = fight.drive.snapshot()?;
    let who = (now.entities.iter())
        .find(|entity| entity.id != player && entity.fighter.is_some())
        .ok_or("the creature is gone")?
        .id;
    let nth = usize::from(seat);
    let place = {
        let vehicle = (fight.drive.catalog().vehicle(InternId::of(FREIGHTER))).ok_or("none")?;
        vehicle.seats[nth].record.at
    };
    let at = sim_core::CraftPos::from_metres(place.map(f64::from)).ok_or("no place")?;
    let on = Attached {
        parent: own,
        slot: AttachSlot::Seat(seat),
        local: RigidState::at(at, sim_core::DetQuat::IDENTITY),
    };
    change_world(&mut fight.drive.universe, CELL, |world| {
        let state = CraftState {
            attached: Some(on),
            ..CraftState::default()
        };
        world.crafts.retain(|(id, _)| *id != who);
        world.crafts.push((who, state));
        world.crafts.sort_unstable_by_key(|(id, _)| *id);
        for (id, craft) in &mut world.crafts {
            if let (true, Some(seats)) = (*id == own, &mut craft.seats) {
                seats.0[nth].occupant = Some(who);
            }
        }
    });
    Ok(who)
}

/// The largest mistake in the aim of the gunner on top, in degrees, over a fight of one
/// minute with an enemy who is not hurt.
fn mistake(fight: &mut Fight) -> Result<f32, String> {
    let foe = enemy(fight, [1_200.0, 300.0, 400.0], 200.0)?;
    let mut most = 0;
    for tick in 0..60 * TICKS_A_SECOND {
        if tick % 50 == 0 {
            for craft in [foe, fight.drive.craft] {
                change_of(fight, craft, |systems| systems.hull = 1_800)?;
            }
        }
        fight.drive.step(Command::default(), None);
        if tick % 25 == 0 {
            let seats = fight.drive.state()?.seats.ok_or("no seats")?;
            let error = seats.0[TOP].error;
            most = (error.iter()).fold(most, |most, error| most.max(error.unsigned_abs()));
        }
    }
    Ok(f32::from(most) * 360.0 / 65_536.0)
}

/// A gunner with Dexterity and Awareness aims better, and there is a limit. The usual
/// gunner is at most 0.7 degrees off.
fn aims_better() -> Result<String, String> {
    let with_skill = |points: u8| -> Result<f32, String> {
        let text = format!(
            r#"
schema = 1

[[records]]
record = "kjk.vehicles:vehicle/freighter"
[records.fields.seats.gunner_top]
crew_skill = {points}
"#
        );
        mistake(&mut freighter(changed(&text)?, PILOT)?)
    };
    let (usual, good, best) = (with_skill(0)?, with_skill(10)?, with_skill(40)?);
    let mut fight = aboard_of(with_gunner()?, PILOT, 0.0)?;
    let who = sit_down(&mut fight, TOP as u8)?;
    let companion = mistake(&mut fight)?;
    let seats = fight.drive.state()?.seats.ok_or("no seats")?;
    let near = |found: f32, most: f32| found <= most + 0.01 && found > most * 0.8;
    check(
        near(usual, 0.7)
            && near(good, 0.42)
            && near(best, 0.28)
            && near(companion, 0.42)
            && seats.0[TOP].occupant == Some(who),
        format!(
            "at most {usual:.2} degrees off without any skill, {good:.2} with 10 points and {best:.2} with 40. A creature with 10 points is {companion:.2} degrees off"
        ),
    )
}

/// A saved game with somebody who repairs goes on in the same way.
fn goes_on() -> Result<String, String> {
    let mut fight = freighter(vehicles()?, ENGINEER)?;
    enemy(&mut fight, [1_200.0, 500.0, 0.0], 200.0)?;
    damage(&mut fight, &[("engine", 100), ("shield", 400)])?;
    fight.wait(3.0);
    let head = fight.drive.universe.to_head().encode();
    let level = fight.drive.level.clone();
    let head = UniverseHead::decode(&head).map_err(|error| error.to_string())?;
    let mut saved = Universe::from_head(&head, |_| level.clone(), UniverseLoadPolicy::default())
        .map_err(|error| error.to_string())?
        .universe;
    let mut input = TickInput::default();
    input.insert(PLAYER, Command::default());
    for _ in 0..6 * TICKS_A_SECOND {
        let own = fight.drive.step(Command::default(), None);
        let tick = fight.drive.tick;
        let step = saved.step(tick, &input, TICK_MS, StepReason::Authority);
        if step.universe_hash() != own.universe_hash() {
            return Err(format!("the loaded game differs in tick {tick}"));
        }
    }
    let [engine] = strengths(&mut fight, ["engine"])?;
    check(
        engine > 150,
        format!("the same for 750 ticks, after which the engine had {engine}‰"),
    )
}

/// The probe group `crews and repairs`.
/// The engineer of the frigate, who has no body, does not repair the ship when it is out of
/// action. A player in the same seat does, and the ship works again.
fn gives_up() -> Result<String, String> {
    // Without its rooms the player gets into the seat from outside.
    let catalog = changed(&format!(
        "schema = 1\n[[records]]\nrecord = {FRIGATE:?}\n[records.fields]\ninside = {{ clear = true }}\n"
    ))?;
    let wreck = LevelCraft {
        vehicle: InternId::of(FRIGATE),
        at: [0.0; 3],
        yaw_deg: 0.0,
        pilot: None,
        is_wreck: true,
    };
    let level = level_on(BoxWorld::new(), catalog.clone())?.with_crafts(vec![wreck]);
    let ship = catalog.vehicle(InternId::of(FRIGATE)).ok_or("no frigate")?;
    let engineer = (ship.seats.iter().position(|seat| seat.name == "engineer"))
        .and_then(|nth| u8::try_from(nth).ok())
        .ok_or("no engineer")?;
    // Whether the ship is still out of action after 3 s, without a player and with one.
    let is_out = |with_player: bool| -> Result<bool, String> {
        let mut drive = Drive::in_level(level.clone(), true)?;
        drive.step(Command::default(), None);
        let crafts = drive.snapshot()?.crafts;
        drive.craft = crafts.first().ok_or("the level has no ship")?.0;
        if with_player {
            drive.enter(engineer);
            drive.seated(engineer)?;
        }
        drive.run(Command::default(), 3.0);
        Ok(ship.is_disabled(drive.state()?.systems.as_ref()))
    };
    let (stays_out, is_back) = (is_out(false)?, !is_out(true)?);
    check(
        stays_out && is_back,
        format!(
            "3 s later the frigate is still out of action: {stays_out}. It works again after a player was its engineer for 3 s: {is_back}"
        ),
    )
}

pub fn probes() -> Checks {
    vec![
        ("a good gunner aims better", aims_better()),
        (
            "an engineer repairs the worst part first",
            works_on_the_worst(),
        ),
        (
            "a crew member without a body repairs",
            works_without_a_body(),
        ),
        (
            "a crew without bodies gives up a ship that is out of action",
            gives_up(),
        ),
        (
            "somebody next to a vehicle repairs it",
            repairs_from_outside(),
        ),
        ("somebody inside repairs the ship", repairs_from_inside()),
        ("a station repairs everything", station_repairs_all()),
        (
            "a station repairs the strongest ship",
            station_repairs_the_strongest(),
        ),
        ("a loaded game repairs the same way", goes_on()),
    ]
}
