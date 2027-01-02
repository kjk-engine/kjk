//! Checks of tow lines: a ship takes a wreck, an empty ship or an object in tow.
//!
//! The player flies a courier with a tow line in open space.

use std::sync::Arc;

use collision::BoxWorld;
use record::parse_record_toml;
use sim::Command;
use sim::notice::Notice;
use sim::probe::{Checks, check};
use sim_core::math::sub;
use sim_core::{InternId, PartInstanceId, SimId};
use sim_world::combat::sheet::factions;
use sim_world::craft::{Contact, CraftPilot, CraftState, FittedPart, Tow, vehicle_buttons};

use crate::docks::level_of;
use crate::guns::{Fight, WHOLE};
use crate::missiles::{arm, seat};
use crate::news::Heard;
use crate::orders::Notes;
use crate::sensors::moved;
use crate::{CELL, COURIER, Drive, ahead, checked, goes_on_from_here, holding, length};

const FRIGATE: &str = "kjk.vehicles:vehicle/frigate";
const CAPSULE: &str = "kjk.vehicles:object/cargo_capsule";
const ANCHOR: &str = "probe.tows:object/anchor";
const TOW_LINE: &str = "kjk.vehicles:part/tow_line";
const REGULAR: &str = "kjk.vehicles:pilot/regular";

/// How much room the line leaves between two crafts, in metres (`tow_line.rec.toml`).
const LENGTH_M: f32 = 25.0;

/// An object that nobody can tow.
const RECORDS: &str = r#"
schema = 1

[[records]]
record = "probe.tows:object/anchor"
[records.fields]
name = "Anchor"
hull = [{ at = [0.0, 0.0, 0.0], half = [2.0, 2.0, 2.0] }]
towable = false
"#;

/// The player in a courier with a tow line. `more` are records on top of those of kjk.
fn flight(more: &str) -> Result<Fight, String> {
    let own = parse_record_toml(&format!("{RECORDS}{more}"), "tows.rec.toml")?;
    let records = vehicle_builtin::records()?.with(&[("probe.tows".to_string(), own)])?;
    let catalog = Arc::new(checked(&records)?);
    let level = level_of("void", BoxWorld::new(), &catalog);
    let mut fight = Fight::with(Drive::in_level(level, true)?, WHOLE)?;
    fight.drive.universe.keep_mod_events(true);
    let ship = fight.drive.craft;
    fit(&mut fight, ship)?;
    Ok(fight)
}

/// Puts a tow line into the courier `craft`.
fn fit(fight: &mut Fight, craft: SimId) -> Result<(), String> {
    change(fight, craft, |craft| {
        craft
            .systems
            .iter_mut()
            .for_each(|own| own.parts.push(line_part()));
    })
}

/// The tow line as a part of a courier.
pub(crate) fn line_part() -> FittedPart {
    FittedPart {
        instance: PartInstanceId(4_000),
        hardpoint: InternId::of("utility_2"),
        part: InternId::of(TOW_LINE),
        integrity: 1_000,
        heat: 0,
        wait_ms: 0,
        on: true,
        hot: false,
    }
}

fn change(
    fight: &mut Fight,
    craft: SimId,
    change: impl FnOnce(&mut CraftState),
) -> Result<(), String> {
    let cell = (fight.drive.universe.cell_mut(CELL)).ok_or("no cell")?;
    cell.sim_mut().change_craft(craft, change);
    Ok(())
}

/// Puts a ship out of action.
pub(crate) fn ruin(craft: &mut CraftState) {
    if let Some(systems) = &mut craft.systems {
        systems.hull = 0;
        systems.parts.iter_mut().for_each(|part| part.integrity = 0);
    }
}

fn wreck(fight: &mut Fight, vehicle: &str, at: [f32; 3]) -> Result<SimId, String> {
    let wreck = fight.target(vehicle, at, 90.0, [0.0; 3])?;
    change(fight, wreck, ruin)?;
    Ok(wreck)
}

/// The pilot presses the key once. What the pilot is told and what the mods hear. The line is
/// ready again afterwards.
fn presses(fight: &mut Fight) -> (Vec<Notice>, Vec<String>) {
    let key = holding(Command::default(), vehicle_buttons::SPECIAL);
    let mut told = Vec::new();
    for command in [key, key, Command::default(), Command::default()] {
        fight.drive.step(command, None);
        told.extend(fight.drive.notices());
    }
    let heard = hears(fight);
    fight.wait(2.1);
    (told, heard)
}

fn hears(fight: &mut Fight) -> Vec<String> {
    let heard = Heard::from(&mut fight.drive.universe);
    heard.list(&["space.tow."], &["to", "reason"])
}

/// What the ship of the player tows.
fn tow(fight: &mut Fight) -> Option<SimId> {
    let ship = fight.drive.universe.craft(fight.drive.craft)?;
    ship.tow.map(|tow| tow.craft)
}

/// How much room is between the ship of the player and `other`, and how fast each is.
fn apart(fight: &mut Fight, other: SimId) -> Result<(f32, [[f32; 3]; 2]), String> {
    let own = fight.drive.craft;
    let mut reach = 0.0;
    let mut bodies = Vec::new();
    for id in [own, other] {
        let state = fight.drive.universe.craft(id);
        let body = (state.and_then(|state| state.body)).ok_or("a craft is gone")?;
        let vehicle = fight.drive.catalog().vehicle(body.class);
        reach += vehicle.ok_or("no such vehicle")?.reach;
        bodies.push(body.body);
    }
    let way = bodies[1].pos.minus(bodies[0].pos);
    Ok((length(way) - reach, [bodies[0].vel, bodies[1].vel]))
}

/// A pilot takes a wreck in tow, flies away with it and lets it go.
fn tows_a_wreck() -> Result<String, String> {
    let mut fight = flight("")?;
    let wreck = wreck(&mut fight, COURIER, [-150.0, 40.0, 10.0])?;
    let began = presses(&mut fight);
    let towed = tow(&mut fight);
    fight.drive.run(ahead(1.0), 15.0);
    let (gap, [own, other]) = apart(&mut fight, wreck)?;
    let differs = length(sub(own, other));
    let body = |fight: &mut Fight| {
        let state = fight.drive.universe.craft(wreck);
        Some(state?.body?.body)
    };
    let rear = body(&mut fight).ok_or("the wreck is gone")?;
    let ship = fight.drive.body()?.body;
    let way = ship.pos.minus(rear.pos);
    let nose = rear.rot.turn_f32([1.0, 0.0, 0.0]);
    let faces = (0..3).map(|axis| nose[axis] * way[axis]).sum::<f32>() / length(way);
    let ended = presses(&mut fight);
    let free = body(&mut fight).ok_or("the wreck is gone")?;
    fight.wait(2.0);
    let later = body(&mut fight).ok_or("the wreck is gone")?;
    let after = tow(&mut fight);
    check(
        began == (vec![], vec!["space.tow.began courier".to_string()])
            && towed == Some(wreck)
            && (gap - LENGTH_M).abs() < 3.0
            && length(own) > 50.0
            && differs < 2.0
            && faces > 0.95
            && ended == (vec![], vec!["space.tow.ended courier let_go".to_string()])
            && after.is_none()
            && free.vel == later.vel,
        format!(
            "after 15 s the wreck was {gap:.1} m behind a ship with {:.0} m/s, {differs:.2} m/s faster or slower than it, and its nose looked at the ship to {faces:.3}. The mods heard {began:?} and {ended:?}. After that it flew on alone: {}",
            length(own),
            free.vel == later.vel
        ),
    )
}

/// What the line takes hold of, and what it leaves alone.
fn chooses() -> Result<String, String> {
    let mut notes = Notes::default();
    let taken = |fight: &mut Fight| {
        let (told, _) = presses(fight);
        (told, tow(fight))
    };
    let mut fight = flight("")?;
    let enemy = fight.target(COURIER, [-60.0, 0.0, 0.0], 0.0, [0.0; 3])?;
    let pilot = CraftPilot::new(InternId::of(REGULAR), factions::HOSTILE_1);
    change(&mut fight, enemy, |craft| craft.pilot = Some(pilot))?;
    fight.target(ANCHOR, [-50.0, 60.0, 0.0], 0.0, [0.0; 3])?;
    let capsule = fight.target(CAPSULE, [-150.0, 0.0, 60.0], 0.0, [0.0; 3])?;
    let found = taken(&mut fight);
    notes.same("a capsule behind an enemy", found, (vec![], Some(capsule)));

    for (what, vehicle, at, vel) in [
        ("a capsule out of reach", CAPSULE, 400.0, [0.0; 3]),
        ("a fast capsule", CAPSULE, 60.0, [0.0, 0.0, 80.0]),
        ("an anchor", ANCHOR, 60.0, [0.0; 3]),
        (
            "a station",
            "kjk.vehicles:vehicle/waystation",
            250.0,
            [0.0; 3],
        ),
    ] {
        let mut fight = flight("")?;
        fight.target(vehicle, [-at, 0.0, 0.0], 0.0, vel)?;
        let found = taken(&mut fight);
        notes.same(what, found, (vec![Notice::OutOfReach], None));
    }

    let mut fight = flight("")?;
    let empty = fight.target(COURIER, [-80.0, 0.0, 0.0], 0.0, [0.0; 3])?;
    let found = taken(&mut fight);
    notes.same("a ship with nobody in it", found, (vec![], Some(empty)));

    // With a target the line takes that one, although the other one is nearer.
    let mut fight = flight("")?;
    let ship = fight.drive.craft;
    fight.target(CAPSULE, [80.0, 6.0, 0.0], 0.0, [0.0; 3])?;
    let far = fight.target(CAPSULE, [150.0, -6.0, 0.0], 0.0, [0.0; 3])?;
    arm(&mut fight, ship)?;
    fight.wait(0.5);
    for _ in 0..3 {
        if seat(&mut fight)?.lock == Some(far) {
            break;
        }
        let next = holding(Command::default(), vehicle_buttons::NEXT_TARGET);
        fight.drive.step(next, None);
        fight.wait(0.5);
    }
    let found = taken(&mut fight);
    notes.same("the target", found, (vec![], Some(far)));
    notes.end("the line took a capsule, an empty ship and the target, and left five others alone")
}

/// A heavy wreck makes the ship slow, and a capsule does not.
fn feels_the_mass() -> Result<String, String> {
    let speed = |vehicle: Option<&str>| -> Result<f32, String> {
        let mut fight = flight("")?;
        if let Some(vehicle) = vehicle {
            let wreck = fight.target(vehicle, [-160.0, 0.0, 0.0], 0.0, [0.0; 3])?;
            if vehicle == FRIGATE {
                change(&mut fight, wreck, ruin)?;
            }
            presses(&mut fight);
            tow(&mut fight).ok_or("the line took nothing")?;
        }
        fight.wait(4.0);
        fight.drive.run(ahead(1.0), 3.0);
        Ok(length(fight.drive.body()?.body.vel))
    };
    let [alone, light, heavy] = [speed(None)?, speed(Some(CAPSULE))?, speed(Some(FRIGATE))?];
    check(
        light > alone * 0.8 && heavy < alone * 0.4,
        format!(
            "after 3 s the ship has {alone:.0} m/s alone, {light:.0} m/s with a capsule and {heavy:.0} m/s with a frigate"
        ),
    )
}

/// Everything that ends a line, and what the mods hear of it.
fn ends() -> Result<String, String> {
    type Break = fn(&mut Fight, SimId) -> Result<(), String>;
    let cases: [(&str, &str, Break); 5] = [
        ("torn", CAPSULE, |fight, other| {
            moved(fight, other, [-700.0, 0.0, 0.0])
        }),
        ("broken", CAPSULE, |fight, _| {
            let ship = fight.drive.craft;
            change(fight, ship, |craft| {
                let parts = craft.systems.iter_mut().flat_map(|own| &mut own.parts);
                parts
                    .filter(|part| part.part == InternId::of(TOW_LINE))
                    .for_each(|part| part.integrity = 0);
            })
        }),
        ("gone", CAPSULE, |fight, other| change(fight, other, ruin)),
        ("manned", COURIER, |fight, other| {
            let pilot = CraftPilot::new(InternId::of(REGULAR), factions::HOSTILE_1);
            change(fight, other, |craft| craft.pilot = Some(pilot))
        }),
        ("moved", COURIER, |fight, other| {
            change(fight, other, |craft| {
                ruin(craft);
                craft
                    .body
                    .iter_mut()
                    .for_each(|body| body.contact = Contact::Ground);
            })
        }),
    ];
    let mut notes = Notes::default();
    for (why, vehicle, ends) in cases {
        let mut fight = flight("")?;
        let other = fight.target(vehicle, [-90.0, 0.0, 0.0], 0.0, [0.0; 3])?;
        presses(&mut fight);
        notes.same("the line holds it", tow(&mut fight), Some(other));
        ends(&mut fight, other)?;
        fight.drive.step(Command::default(), None);
        let name = vehicle.rsplit('/').next().unwrap_or(vehicle);
        let wanted = vec![format!("space.tow.ended {name} {why}")];
        notes.same(why, hears(&mut fight), wanted);
        notes.same("the line is free", tow(&mut fight), None);
    }
    notes.end("five reasons, each with its word")
}

/// A wreck does not break up on the line, and it does when the line let it go.
fn stays_whole() -> Result<String, String> {
    let mut fight = flight(
        "\n[[records]]\nrecord = \"kjk.vehicles:vehicle/courier\"\n[records.fields]\nbreaks_up_ms = 2000\n",
    )?;
    let wreck = wreck(&mut fight, COURIER, [-90.0, 0.0, 0.0])?;
    presses(&mut fight);
    fight.wait(3.0);
    let is_there = fight.drive.universe.craft(wreck).is_some();
    presses(&mut fight);
    fight.wait(1.0);
    let is_gone = fight.drive.universe.craft(wreck).is_none();
    check(
        is_there && is_gone,
        format!("there after 5 s on the line: {is_there}, gone 3 s after that: {is_gone}"),
    )
}

/// Two crafts with a line between them stay in one cell, however far apart they are.
fn one_cell() -> Result<String, String> {
    let is_one = |is_towed: bool| -> Result<bool, String> {
        let mut fight = flight(
            "\n[[records]]\nrecord = \"kjk.vehicles:part/tow_line\"\n[records.fields.active]\nreach_m = 60000\n",
        )?;
        fight.drive.universe.set_space_lives(true);
        let wreck = wreck(&mut fight, COURIER, [-30_000.0, 0.0, 0.0])?;
        if is_towed {
            let ship = fight.drive.craft;
            change(&mut fight, ship, |craft| {
                craft.tow = Some(Tow { craft: wreck })
            })?;
        }
        fight.wait(15.0);
        let ship = fight.drive.craft;
        let universe = &mut fight.drive.universe;
        let homes = [ship, wreck].map(|id| universe.entity_cell(id));
        Ok(homes[0].is_some() && homes[0] == homes[1])
    };
    let (towed, free) = (is_one(true)?, is_one(false)?);
    check(
        towed && !free,
        format!(
            "30 km apart, the two are in one cell with a line: {towed}, and without one: {free}"
        ),
    )
}

/// A loaded game and a client that runs ahead have the same line.
fn goes_on() -> Result<String, String> {
    let mut fight = flight("")?;
    wreck(&mut fight, COURIER, [-120.0, 50.0, 0.0])?;
    presses(&mut fight);
    tow(&mut fight).ok_or("the line took nothing")?;
    fight.drive.run(ahead(1.0), 2.0);
    goes_on_from_here(&mut fight.drive, ahead(1.0))
}

/// A move of the origin of the cell changes nothing on a line.
fn origin_moves() -> Result<String, String> {
    type Seen = Vec<(f32, [[f32; 3]; 2])>;
    let run = |moves: bool| -> Result<Seen, String> {
        let mut fight = flight("")?;
        let wreck = wreck(&mut fight, COURIER, [-120.0, 50.0, 0.0])?;
        presses(&mut fight);
        tow(&mut fight).ok_or("the line took nothing")?;
        let mut seen = Vec::new();
        for tick in 0..500 {
            fight.drive.step(ahead(1.0), None);
            seen.push(apart(&mut fight, wreck)?);
            if moves && tick % 50 == 20 {
                // There and back again, because a craft can be at most 131 km from the origin.
                let way = if tick % 100 == 20 { 1 } else { -1 };
                let steps = [40, -25, 7].map(|steps| steps * way);
                fight.drive.universe.rebase_frame(CELL, steps)?;
            }
        }
        Ok(seen)
    };
    let (still, moved) = (run(false)?, run(true)?);
    let differs = still
        .iter()
        .zip(&moved)
        .position(|(own, other)| own != other);
    check(
        differs.is_none(),
        format!("with ten moves in 500 ticks, the first tick that differs is {differs:?}"),
    )
}

/// Records of tow lines that make no sense are refused with the field in the message.
fn refuses() -> Result<String, String> {
    let mut said = Vec::new();
    for (part, field, value) in [
        ("tow_line", "strength_kn", "0"),
        ("tow_line", "length_m", "{ clear = true }"),
        ("tractor_beam", "length_m", "30"),
        ("afterburner", "reach_m", "30"),
    ] {
        let text = format!(
            "\n[[records]]\nrecord = \"kjk.vehicles:part/{part}\"\n[records.fields.active]\n{field} = {value}\n"
        );
        match flight(&text) {
            Ok(_) => return Err(format!("{field} = {value} of {part} was not refused")),
            Err(error) if error.contains(field) => said.push(format!("{part} {field}")),
            Err(error) => return Err(format!("the message about {field} is: {error}")),
        }
    }
    Ok(format!("refused: {}", said.join(", ")))
}

/// The probe group `tow lines`.
pub fn probes() -> Checks {
    vec![
        ("a pilot tows a wreck", tows_a_wreck()),
        ("what a tow line takes", chooses()),
        ("a heavy wreck slows the ship down", feels_the_mass()),
        ("what ends a tow line", ends()),
        ("a wreck in tow does not break up", stays_whole()),
        ("a tow line keeps a cell together", one_cell()),
        ("a loaded game and a client have the same line", goes_on()),
        (
            "a move of the origin changes nothing on a line",
            origin_moves(),
        ),
        ("wrong records of tow lines", refuses()),
    ]
}
