//! Checks of the parts of vehicles: how they share the power, how hot they get, what
//! their keys do, and how a vehicle gets other parts.

use collision::BoxWorld;
use record::{ContentRecords, parse_record_toml};
use rules::RuleBook;
use sim::action::{Action, CheatOrder};
use sim::cheats::{Outcome, Rule};
use sim::combat::sheet::{Ability, skills};
use sim::notice::Notice;
use sim::probe::{Checks, check};
use sim::{Command, StepReason, TickInput, Universe, UniverseHead, UniverseLoadPolicy};
use sim_core::craft::Stat;
use sim_core::{CraftPos, InternId, PartInstanceId, SimId};
use sim_world::craft::{
    ControlFrame, CraftBody, CraftMissile, CraftState, CraftStats, CraftSystems, FittedPart, Load,
    RigidState, vehicle_buttons,
};
use vehicle_api::{BALANCED, Channel, Effect, PartRules, VehicleCatalog, VehicleDef};

use crate::guns::{Fight, WHOLE, firing};
use crate::{
    BIKE, CELL, COURIER, Drive, PLAYER, TICK_MS, TICKS_A_SECOND, ahead, checked, holding, vehicles,
};

const SCOUT: &str = "kjk.vehicles:loadout/courier_scout";
const MISSILE: &str = "kjk.vehicles:shot/concussion_missile";

/// A bike with a booster that a mod adds without any code, and a reactor that is too
/// small for a courier.
const TUNED: &str = r#"
schema = 1

[[records]]
record = "probe.parts:part/booster"
[records.fields]
name = "Racing booster"
kind = "booster"
mass_kg = 10
[records.fields.tuning_deltas]
top_speed_add_m_s = 12.0
accel_mul = 1.2
[records.fields.active]
effect = "afterburner_burst"
slot = "boost"
duration_ms = 1500
cooldown_ms = 4000

[[records]]
record = "kjk.vehicles:vehicle/speeder_bike"
[records.fields.loadout]
booster = "probe.parts:part/booster"

[[records]]
record = "probe.parts:part/crafted_engine"
[records.fields]
name = "Crafted engine"
kind = "engine"
size = 2
[records.fields.rolled]
accel = [50, 200]
top_speed = [10, 100]
yaw = [50, 200]
shield = [10, 100]
signature = [-100, -10]

[[records]]
record = "probe.parts:part/tiny_reactor"
[records.fields]
name = "Tiny reactor"
kind = "reactor"
size = 1
power_output = 12

[[records]]
record = "probe.parts:part/first_gun"
[records.fields]
name = "First gun"
kind = "weapon"
power_draw = 3
priority = 1
[records.fields.gun]
shot = "kjk.vehicles:shot/light_laser"
interval_ms = 200

[[records]]
record = "probe.parts:loadout/dark"
[records.fields]
name = "Dark"
vehicle = "kjk.vehicles:vehicle/courier"
[records.fields.parts]
reactor = "probe.parts:part/tiny_reactor"
engine_left = "kjk.vehicles:part/ion_engine"
engine_right = "kjk.vehicles:part/ion_engine"
gun_left = "kjk.vehicles:part/light_laser_cannon"
shield = "kjk.vehicles:part/light_shield"
"#;

fn tuned() -> Result<VehicleCatalog, String> {
    let own = [(
        "probe.parts".to_string(),
        parse_record_toml(TUNED, "probe.rec.toml")?,
    )];
    let records: ContentRecords = vehicle_builtin::records()?.with(&own)?;
    checked(&records)
}

fn rules() -> PartRules {
    sim::part_rules(&RuleBook::defaults())
}

/// The player in the pilot's seat of a whole courier, with all of its parts on.
fn flight() -> Result<Fight, String> {
    let drive = Drive::on_foot(BoxWorld::new(), tuned()?, true)?;
    let mut fight = Fight::with(drive, WHOLE)?;
    change(&mut fight, |systems| {
        for part in &mut systems.parts {
            part.on = true;
            // The universe gives the number, as it does in a game.
            part.instance = PartInstanceId::default();
        }
        systems.shields = [300, 300, 0, 0];
    })?;
    fight.wait(0.1);
    Ok(fight)
}

/// Changes the systems of the player's ship.
fn change(fight: &mut Fight, by: impl FnOnce(&mut CraftSystems)) -> Result<(), String> {
    let own = fight.drive.craft;
    change_of(fight, own, by)
}

/// Changes the systems of the ship `own`.
pub(crate) fn change_of(
    fight: &mut Fight,
    own: SimId,
    by: impl FnOnce(&mut CraftSystems),
) -> Result<(), String> {
    let cell = fight.drive.universe.cell_mut(CELL).ok_or("no cell")?;
    cell.sim_mut().change_craft(own, |craft| {
        if let Some(systems) = &mut craft.systems {
            by(systems);
        }
    });
    Ok(())
}

fn own(fight: &mut Fight) -> Result<CraftSystems, String> {
    let own = fight.drive.craft;
    fight.systems(own)
}

fn stats(fight: &mut Fight) -> Result<CraftStats, String> {
    fight.drive.state()?.stats.ok_or("no stats".into())
}

fn pressing(button: u16) -> Command {
    holding(Command::default(), button)
}

/// The part in the hardpoint `at` of the player's ship.
fn part(fight: &mut Fight, at: &str) -> Result<FittedPart, String> {
    let id = InternId::of(at);
    (own(fight)?.parts.into_iter())
        .find(|part| part.hardpoint == id)
        .ok_or_else(|| format!("there is nothing in {at}"))
}

/// The place in the list of the part in the hardpoint `at`.
fn place(vehicle: &VehicleDef, systems: &CraftSystems, at: &str) -> Result<usize, String> {
    let hardpoint = vehicle.hardpoints.iter().find(|own| own.name == at);
    let id = hardpoint.ok_or("no such hardpoint")?.id;
    (systems.parts.iter().position(|part| part.hardpoint == id))
        .ok_or_else(|| format!("there is nothing in {at}"))
}

/// A new craft of the record `name`.
fn craft_of<'c>(
    catalog: &'c VehicleCatalog,
    name: &str,
) -> Result<(&'c VehicleDef, CraftSystems), String> {
    let (vehicle, parts) = catalog.named(InternId::of(name)).ok_or("no such record")?;
    let at = CraftPos::from_metres([0.0; 3]).ok_or("no place")?;
    let body = RigidState::at(at, vehicle_api::turned([0.0; 3]));
    let craft = catalog.craft_with(
        (vehicle, parts),
        body,
        sim_core::Medium::Vacuum,
        Default::default,
    );
    Ok((vehicle, craft.systems.ok_or("the craft has no systems")?))
}

/// With too little power the last parts of a channel stop, and the pips say which
/// channel that is. Without a reactor everything works, and with a broken one nothing.
fn shares_power() -> Result<String, String> {
    let (catalog, rules) = (tuned()?, rules());
    let (_, whole) = craft_of(&catalog, COURIER)?;
    let supply = catalog.supply(&whole, &rules);
    let all = (0..whole.parts.len()).all(|nth| supply.works(nth));

    let (vehicle, mut dark) = craft_of(&catalog, "probe.parts:loadout/dark")?;
    let parts = ["engine_left", "engine_right", "gun_left", "shield"];
    let places = parts.map(|at| place(vehicle, &dark, at));
    let on = |systems: &CraftSystems| -> Result<[bool; 4], String> {
        let supply = catalog.supply(systems, &rules);
        let mut on = [false; 4];
        for (on, place) in on.iter_mut().zip(&places) {
            *on = supply.works(place.clone()?);
        }
        Ok(on)
    };
    // The engines and the gun need 3 each and the shield needs 6. The reactor makes 12.
    let mut found = vec![on(&dark)?];
    for first in 0..3 {
        dark.pips = VehicleCatalog::favoured(BALANCED, first, &rules);
        found.push(on(&dark)?);
    }
    let reactor = place(vehicle, &dark, "reactor")?;
    dark.parts[reactor].integrity = 0;
    found.push(on(&dark)?);
    dark.parts.remove(reactor);
    let places = parts.map(|at| place(vehicle, &dark, at));
    let supply = catalog.supply(&dark, &rules);
    let without = places
        .into_iter()
        .all(|place| place.is_ok_and(|place| supply.works(place)));
    let used = |on: &[bool; 4]| -> u32 {
        (on.iter().zip([3, 3, 3, 6]))
            .map(|(on, draw)| u32::from(*on) * draw)
            .sum()
    };
    let is_right = found[..4].iter().all(|on| used(on) <= 12)
        && found[1][..2] == [true; 2]
        && found[2][3]
        && found[3][2]
        && found[4] == [false; 4];
    check(
        all && without && is_right,
        format!(
            "all parts of the courier work {all}. With 12 units for 15 the engines, the gun and the shield work {found:?} in balance, for the engines, the shields, the weapons and with a broken reactor. Without a reactor all work {without}"
        ),
    )
}

/// The key for a channel gives it 7 pips once, also when it is held. The next press
/// brings the balance back.
fn presets() -> Result<String, String> {
    let mut fight = flight()?;
    let usual = stats(&mut fight)?;
    let mut found = Vec::new();
    for button in [0, 0, 1, 2] {
        for _ in 0..15 {
            fight
                .drive
                .step(pressing(vehicle_buttons::POWER[button]), None);
        }
        found.push(own(&mut fight)?.pips);
        if found.len() == 1 {
            let faster = stats(&mut fight)?.top_speed / usual.top_speed;
            let gain = rules().gain[0];
            let wanted = 1.0 + gain * 0.75;
            if (faster - wanted).abs() > 0.001 {
                return Err(format!(
                    "the ship is {faster:.3} times as fast and not {wanted:.3}"
                ));
            }
        }
        fight.wait(0.1);
    }
    let sums = found
        .iter()
        .all(|pips| pips.iter().map(|pips| u32::from(*pips)).sum::<u32>() == 16);
    check(
        sums && found == [[7, 3, 3, 3], BALANCED, [3, 7, 3, 3], [3, 3, 7, 3]],
        format!("engines, engines again, shields and weapons give {found:?}"),
    )
}

/// More power for the weapons means more shots.
fn guns_are_faster() -> Result<String, String> {
    let mut shots = Vec::new();
    for first in [None, Some(2), Some(0)] {
        let mut fight = flight()?;
        if let Some(first) = first {
            fight
                .drive
                .step(pressing(vehicle_buttons::POWER[first]), None);
        }
        shots.push(fight.fire(5 * TICKS_A_SECOND)?.len());
    }
    let share = |nth: usize| shots[nth] as f32 / shots[0] as f32;
    let gain = rules().gain[2];
    let [more, less] = [0.75, -0.25].map(|part| 1.0 + gain * part);
    check(
        (share(1) - more).abs() < 0.06 && (share(2) - less).abs() < 0.06,
        format!(
            "in 5 s the guns fire {} shots in balance, {} with the power and {} without it",
            shots[0], shots[1], shots[2]
        ),
    )
}

/// A gun that fires all the time gets too hot, stops, and works again when it has
/// cooled down.
fn gets_hot() -> Result<String, String> {
    let mut fight = flight()?;
    let (mut stopped, mut again) = (None, None);
    let mut most = 0;
    for tick in 0..60 * TICKS_A_SECOND {
        fight.drive.step(firing(), None);
        let gun = part(&mut fight, "gun_left")?;
        most = most.max(gun.heat);
        match (stopped, again) {
            (None, _) if gun.hot => stopped = Some((tick, own(&mut fight)?.hull)),
            (Some(_), None) if !gun.hot => {
                again = Some((tick, gun.heat));
                break;
            }
            _ => {}
        }
        if gun.hot && gun.wait_ms > 200 {
            return Err("a gun that is too hot fires".into());
        }
    }
    let seconds = |tick: u64| tick as f32 / TICKS_A_SECOND as f32;
    let (Some((stopped, _)), Some((again, heat))) = (stopped, again) else {
        return Err(format!(
            "the gun never stopped or never started again, and its heat was {most}"
        ));
    };
    let rules = rules();
    // It is hot at 1,000 and cools down to the number in the rulebook.
    let rest = f32::from(1_000 - rules.cooled_at) / rules.cool_per_s as f32;
    check(
        most == 1_000
            && heat <= rules.cooled_at
            && (seconds(again - stopped) - rest).abs() < 0.3
            && seconds(stopped) > 10.0,
        format!(
            "the gun stopped after {:.1} s and fired again after {:.1} s of rest",
            seconds(stopped),
            seconds(again - stopped)
        ),
    )
}

/// One of two engines is broken. The ship has half its thrust, turns more slowly, and
/// turns to the side of the broken engine while the pilot only goes ahead. The pilot can
/// steer against that.
fn engine_loss() -> Result<String, String> {
    let mut fight = flight()?;
    let whole = stats(&mut fight)?;
    change(&mut fight, |systems| {
        let left = InternId::of("engine_left");
        for part in systems
            .parts
            .iter_mut()
            .filter(|part| part.hardpoint == left)
        {
            part.integrity = 0;
        }
    })?;
    fight.wait(0.1);
    let (half, rules) = (stats(&mut fight)?, rules());
    let turned = |fight: &mut Fight, command: Command| -> Result<f32, String> {
        let before = crate::heading(&fight.drive.body()?.body);
        fight.drive.run(command, 1.0);
        Ok(crate::heading(&fight.drive.body()?.body) - before)
    };
    let pulled = turned(&mut fight, ahead(1.0))?;
    // As much of the stick as the engine turns the ship, to the other side.
    let against = turned(
        &mut fight,
        crate::turning(ahead(1.0), [0.0, -rules.pull, 0.0]),
    )?;
    let share = |of: fn(&CraftStats) -> f32| of(&half) / of(&whole);
    let (thrust, turn) = (share(|stats| stats.thrust[0]), share(|stats| stats.turn[1]));
    let wanted = half.turn[1] * rules.pull;
    check(
        whole.pull == [0.0; 2]
            && (thrust - 0.5).abs() < 0.001
            && (turn - (1.0 - rules.turn_lost * 0.5)).abs() < 0.001
            && (half.pull[1] - wanted).abs() < 0.001
            && half.pull[0].abs() < 0.001
            && pulled > 3.0
            && against.abs() < pulled * 0.35,
        format!(
            "with one engine the ship has {thrust:.2} of its thrust and {turn:.2} of its turn rate, turns {pulled:.1} degrees to the left in a second, and {against:.1} degrees when the pilot steers against it"
        ),
    )
}

/// A crafted part changes up to four numbers of its ship by chance. It keeps them, and another
/// part of the same kind has others.
fn rolls() -> Result<String, String> {
    let (catalog, rules) = (tuned()?, rules());
    let part = (catalog.part(InternId::of("probe.parts:part/crafted_engine")))
        .ok_or("there is no crafted engine")?;
    let of = |number: u64| part.rolls(PartInstanceId(number)).collect::<Vec<_>>();
    let all: Vec<_> = (1..=200).map(of).collect();
    let within = all.iter().flatten().all(|(stat, by)| match stat {
        Stat::Signature => (-100..=-10).contains(by),
        Stat::Accel | Stat::Yaw => (50..=200).contains(by),
        _ => (10..=100).contains(by),
    });
    let has_four = all.iter().all(|rolls| rolls.len() == 4);
    let differs = all.windows(2).filter(|pair| pair[0] != pair[1]).count();
    if !within || !has_four || differs < 190 || of(7) != all[6] || !of(0).is_empty() {
        return Err(format!("the engines have {:?} and so on", &all[..3]));
    }
    // What one such engine does to a whole ship.
    let (vehicle, mut systems) = craft_of(&catalog, COURIER)?;
    let body = CraftBody::new(
        vehicle.id,
        vehicle.tuning(sim_core::Medium::Vacuum),
        RigidState::default(),
    );
    let stats = |systems: &CraftSystems| {
        (catalog.stats(&body, Some(systems), Load::default(), &rules)).ok_or("no stats")
    };
    let left = place(vehicle, &systems, "engine_left")?;
    systems.parts[left].part = part.id;
    systems.parts[left].instance = PartInstanceId::default();
    let plain = stats(&systems)?;
    let number = (1..=200)
        .find(|number| of(*number).iter().any(|(stat, _)| *stat == Stat::Accel))
        .ok_or("no engine speeds a ship up")?;
    systems.parts[left].instance = PartInstanceId(number);
    let rolled = stats(&systems)?;
    let by = (of(number).iter())
        .find(|(stat, _)| *stat == Stat::Accel)
        .map_or(0, |(_, by)| *by);
    let share = rolled.thrust[0] / plain.thrust[0];
    check(
        (share - 1.0 - f32::from(by) / 1_000.0).abs() < 0.001,
        format!(
            "each of 200 engines has 4 numbers, and {differs} differ from the one before. An engine with {by} thousandths more thrust makes the ship {share:.3} times as strong"
        ),
    )
}

/// A cargo as heavy as the ship halves its thrust until it is gone. A pilot with 8 points of
/// Dexterity modifier and Awareness turns the ship 8% faster, and there is a limit.
fn crew_and_cargo() -> Result<String, String> {
    let mut fight = flight()?;
    // The player begins with skills. At first the pilot has none.
    crate::repairs::train(&mut fight.drive, |sheet| {
        sheet.abilities[Ability::Dexterity as usize] = 10;
        sheet.skills[skills::AWARENESS] = 0;
    })?;
    fight.wait(0.1);
    let plain = stats(&mut fight)?;
    let own = fight.drive.craft;
    let loaded = |fight: &mut Fight, kg: f32| -> Result<CraftStats, String> {
        let cell = fight.drive.universe.cell_mut(CELL).ok_or("no cell")?;
        cell.sim_mut().change_craft(own, |craft| {
            if let Some(stats) = &mut craft.stats {
                stats.load.cargo_kg = kg;
            }
        });
        fight.wait(0.1);
        stats(fight)
    };
    let full = loaded(&mut fight, plain.mass_kg)?;
    let empty = loaded(&mut fight, 0.0)?;
    let mut skilled = |points: u8| -> Result<f32, String> {
        crate::repairs::train(&mut fight.drive, |sheet| {
            sheet.abilities[Ability::Dexterity as usize] = 14;
            sheet.skills[skills::AWARENESS] = (points - 2) as _;
        })?;
        fight.wait(0.1);
        Ok(stats(&mut fight)?.turn[1] / plain.turn[1])
    };
    let (good, best) = (skilled(8)?, skilled(60)?);
    let share = full.thrust[0] / plain.thrust[0];
    check(
        (share - 0.5).abs() < 0.001
            && (full.thrust[1] / plain.thrust[1] - 0.5).abs() < 0.001
            && (full.mass_kg - 2.0 * plain.mass_kg).abs() < 1.0
            && empty == plain
            && (good - 1.08).abs() < 0.001
            && (best - 1.15).abs() < 0.001,
        format!(
            "with the cargo the ship has {share:.2} of its thrust. A pilot with 8 points turns it {good:.2} times as fast and one with 60 points {best:.2} times"
        ),
    )
}

/// The afterburner makes the ship faster for as long as its record says, and cannot
/// be used again before it has rested.
fn afterburner() -> Result<String, String> {
    let mut fight = flight()?;
    let usual = stats(&mut fight)?.boost_speed;
    let command = holding(ahead(1.0), vehicle_buttons::SPECIAL);
    let (mut fast, mut starts, mut was) = (0_u32, 0, false);
    let seconds = 12.5;
    for _ in 0..(seconds * TICKS_A_SECOND as f32) as u64 {
        fight.drive.step(command, None);
        let now = stats(&mut fight)?.boost_speed > usual * 1.2;
        fast += u32::from(now);
        starts += u32::from(now && !was);
        was = now;
    }
    let burns = fast as f32 / TICKS_A_SECOND as f32;
    let heat = part(&mut fight, "booster")?.heat;
    check(
        starts == 2 && (3.0..3.7).contains(&burns) && heat > 0,
        format!("in {seconds} s it burned {starts} times, {burns:.2} s in all"),
    )
}

/// An overcharged shield charges faster, also right after a hit.
fn overcharge() -> Result<String, String> {
    let mut points = Vec::new();
    for uses in [false, true] {
        let mut fight = flight()?;
        refit(&mut fight, SCOUT)?;
        change(&mut fight, |systems| {
            systems.shields = [0; 4];
            systems.shield_wait_ms = [3_000; 4];
        })?;
        if uses {
            fight.drive.step(pressing(vehicle_buttons::SPECIAL), None);
        }
        fight.wait(2.0);
        points.push(own(&mut fight)?.shields[0]);
    }
    check(
        points[0] == 0 && points[1] >= 100,
        format!(
            "2 s after a hit the shield has {} points, and {} with the overcharger",
            points[0], points[1]
        ),
    )
}

/// A cloaked ship is found only from close by.
fn cloak() -> Result<String, String> {
    let (catalog, rules) = (vehicles()?, rules());
    let (vehicle, mut systems) = craft_of(&catalog, SCOUT)?;
    let signature = |systems: &CraftSystems| {
        let supply = catalog.supply(systems, &rules);
        (catalog.senses(vehicle, Some((systems, &supply)), &rules)).signature
    };
    let before = signature(&systems);
    let pressed = ControlFrame {
        buttons: vehicle_buttons::SPECIAL,
        ..ControlFrame::default()
    };
    let ran = catalog.run_parts(&mut systems, &pressed, (TICK_MS.into(), TICK_MS), &rules);
    let hidden = signature(&systems);
    let mut ticks = 0;
    while catalog.has_effect(&systems, Effect::SensorCloak) && ticks < 10_000 {
        ticks += 1;
        let now = u64::from(TICK_MS) * (1 + ticks);
        catalog.run_parts(
            &mut systems,
            &ControlFrame::default(),
            (now, TICK_MS),
            &rules,
        );
    }
    let after = signature(&systems);
    let seconds = ticks as f32 / TICKS_A_SECOND as f32;
    check(
        ran.started.contains(&Effect::SensorCloak)
            && (hidden - before * rules.cloaked).abs() < 0.001
            && (after - before).abs() < 0.001
            && (seconds - 12.0).abs() < 0.1,
        format!("the signature goes from {before} to {hidden} for {seconds:.1} s"),
    )
}

/// Chaff leads most missiles astray, and the share is that of the record.
fn chaff() -> Result<String, String> {
    let mut fight = flight()?;
    let target = fight.drive.craft;
    let shooter = fight.target(COURIER, [-3_000.0, 0.0, 0.0], 0.0, [0.0; 3])?;
    let middle = fight.middle()?;
    let start_ms = fight.drive.snapshot()?.time_ms;
    let count = 100;
    let kind = InternId::of(MISSILE);
    for nth in 0..count {
        let at = [middle[0] - 2_000.0, middle[1] + 6.0 * nth as f32, middle[2]];
        let at = CraftPos::from_metres(at.map(f64::from)).ok_or("too far away")?;
        let body = RigidState {
            vel: [300.0, 0.0, 0.0],
            ..RigidState::at(at, vehicle_api::turned([0.0; 3]))
        };
        let state = CraftState {
            body: Some(CraftBody::new(kind, InternId::NONE, body)),
            missile: Some(CraftMissile {
                shooter,
                gun: 0,
                gunner: None,
                target: Some(target),
                part: None,
                start_ms,
            }),
            ..CraftState::default()
        };
        (fight.drive.universe.spawn_craft_in_cell(CELL, &state)).ok_or("no number is left")?;
    }
    let follow = |fight: &mut Fight| -> Result<usize, String> {
        let snapshot = fight.drive.snapshot()?;
        let missiles = snapshot
            .crafts
            .iter()
            .filter_map(|(_, craft)| craft.missile);
        Ok(missiles
            .filter(|missile| missile.target == Some(target))
            .count())
    };
    fight.drive.step(Command::default(), None);
    let before = follow(&mut fight)?;
    fight
        .drive
        .step(pressing(vehicle_buttons::COUNTERMEASURES), None);
    let after = follow(&mut fight)?;
    // The dice of 100 missiles with a chance of 70% are between these with a very high
    // probability.
    check(
        before == count && (15..=45).contains(&after),
        format!("{before} missiles followed the ship, and {after} still did after the chaff"),
    )
}

/// Asks for other parts as the console does, and returns what the player was told.
pub(crate) fn refit(fight: &mut Fight, parts: &str) -> Result<Vec<Notice>, String> {
    let allowed = CheatOrder::Policy(Rule::Host);
    fight
        .drive
        .step(Command::default(), Some(Action::Cheat(allowed)));
    fight.drive.notices();
    let order = CheatOrder::Refit(InternId::of(parts));
    fight
        .drive
        .step(Command::default(), Some(Action::Cheat(order)));
    Ok(fight.drive.notices())
}

/// The console changes the parts of the vehicle that the player sits in. A part that
/// stays keeps its number and its damage.
fn refits() -> Result<String, String> {
    let mut fight = flight()?;
    let gun = InternId::of("gun_left");
    change(&mut fight, |systems| {
        for part in &mut systems.parts {
            part.integrity = 400;
        }
    })?;
    fight.wait(0.1);
    let before = own(&mut fight)?;
    let told = refit(&mut fight, SCOUT)?;
    let scout = own(&mut fight)?;
    let find = |systems: &CraftSystems, at: InternId| {
        systems
            .parts
            .iter()
            .find(|part| part.hardpoint == at)
            .copied()
    };
    let reactor = InternId::of("reactor");
    let stays = find(&before, reactor) == find(&scout, reactor);
    let new = find(&scout, gun).ok_or("no gun")?;
    let is_new = new.part == InternId::of("kjk.vehicles:part/light_ion_cannon")
        && new.integrity == 1_000
        && Some(new.instance) != find(&before, gun).map(|part| part.instance);
    let mut numbers: Vec<u64> = scout.parts.iter().map(|part| part.instance.0).collect();
    numbers.sort_unstable();
    numbers.dedup();
    let unique = numbers.len() == scout.parts.len() && !numbers.contains(&0);
    refit(&mut fight, COURIER)?;
    let back = own(&mut fight)?.parts.len() == before.parts.len();
    let bike = refit(&mut fight, BIKE)?;
    let wrong = [Notice::Cheat(Outcome::WrongVehicle)];
    let unknown = refit(&mut fight, "kjk.vehicles:loadout/none")?;
    check(
        told.is_empty()
            && stays
            && is_new
            && unique
            && back
            && bike == wrong
            && unknown == [Notice::Cheat(Outcome::Unknown)],
        format!(
            "the reactor stays {stays}, the gun is new {is_new}, all numbers are different {unique} ({numbers:?}), the usual parts come back {back}, and for a bike the player is told {bike:?}"
        ),
    )
}

/// When the power is not enough for two guns, the gun with the lower priority stops. Of two guns
/// with the same priority the later one stops.
fn priority() -> Result<String, String> {
    let catalog = tuned()?;
    let vehicle = catalog.vehicle(InternId::of(COURIER)).ok_or("no courier")?;
    let works = |right: &str| {
        let gun = "kjk.vehicles:part/light_laser_cannon";
        let parts = [
            ("reactor", "probe.parts:part/tiny_reactor"),
            ("engine_left", "kjk.vehicles:part/ion_engine"),
            ("engine_right", "kjk.vehicles:part/ion_engine"),
            ("shield", "kjk.vehicles:part/light_shield"),
            ("gun_left", gun),
            ("gun_right", right),
        ];
        let parts = parts.map(|(at, part)| (at.to_string(), part.to_string()));
        let mut systems = CraftSystems {
            pips: BALANCED,
            ..CraftSystems::default()
        };
        let fits = catalog.refit(
            vehicle,
            &mut systems,
            &parts.into(),
            PartInstanceId::default,
        );
        fits.map_err(|misfits| format!("{misfits:?}"))?;
        let supply = catalog.supply(&systems, &rules());
        Ok::<_, String>(["gun_left", "gun_right"].map(|at| {
            let mut fitted = systems.parts.iter();
            let nth = fitted.position(|part| part.hardpoint == InternId::of(at));
            nth.is_some_and(|nth| supply.works(nth))
        }))
    };
    let same = works("kjk.vehicles:part/light_laser_cannon")?;
    let first = works("probe.parts:part/first_gun")?;
    check(
        same == [true, false] && first == [false, true],
        format!(
            "with the same priority the left and the right gun work {same:?}, and with a higher priority for the right gun {first:?}"
        ),
    )
}

/// A booster that is written as in the design, with a trail and a sound of its own, and a gun
/// with two simpler models for a view from far away.
const LOOKS: &str = r#"
schema = 1

[[records]]
record = "probe.looks:part/twin_ion_booster"
[records.fields]
name = "Twin Ion Afterburner"
kind = "booster"
size = 1
mass_kg = 28
power_draw = 4
heat_per_s = 12
model = "mod_swp_twin_ion"
vfx = { boost_trail = "ion_blue_trail" }
audio = { engine_loop = "swp_ion_hum" }
[records.fields.tuning_deltas]
top_speed_mul = 1.15
boost_speed_add_m_s = 22.0
accel_mul = 1.25
[records.fields.active]
effect = "afterburner_burst"
slot = "boost"
duration_ms = 2500
cooldown_ms = 8000
heat_cost = 35

[[records]]
record = "probe.looks:part/fine_gun"
[records.fields]
name = "Fine gun"
kind = "weapon"
model = "fine"
lods = [{ model = "plain", from_m = 80.0 }, { model = "box", from_m = 400.0 }]
[records.fields.gun]
shot = "kjk.vehicles:shot/light_laser"
interval_ms = 200
"#;

/// The records of parts say how the parts look and sound. The paint of a vehicle comes from a
/// part, and a broken part gives no paint. Wrong looks are refused with the name of the field.
fn looks() -> Result<String, String> {
    let with = |more: &str| {
        let own = parse_record_toml(&format!("{LOOKS}{more}"), "looks.rec.toml")?;
        checked(&vehicle_builtin::records()?.with(&[("probe.looks".to_string(), own)])?)
    };
    let catalog = with("")?;
    let bike = catalog.vehicle(InternId::of(BIKE)).ok_or("no bike")?;
    let parts = [
        ("booster", "probe.looks:part/twin_ion_booster"),
        ("paint", "kjk.vehicles:part/red_paint"),
    ];
    let parts = parts.map(|(at, part)| (at.to_string(), part.to_string()));
    let mut systems = CraftSystems::default();
    let fits = catalog.refit(bike, &mut systems, &parts.into(), PartInstanceId::default);
    fits.map_err(|misfits| format!("{misfits:?}"))?;
    let paint = catalog.paint(&systems);
    for part in &mut systems.parts {
        part.integrity = 0;
    }
    let bare = catalog.paint(&systems);
    let gun = catalog.part(InternId::of("probe.looks:part/fine_gun"));
    let gun = gun.ok_or("no gun")?;
    let seen = [10.0, 79.0, 80.0, 399.0, 1_000.0].map(|away_m| gun.lod_at(away_m));
    let mut said = Vec::new();
    for (line, field) in [
        ("paint = [1.0, 2.0, 0.0]", "paint"),
        ("glow = [-1.0, 0.0, 0.0]", "glow"),
        ("vfx = { flash = \"trail\" }", "vfx.flash"),
        ("vfx = { active = \"trail\" }", "vfx.active"),
        (
            "lods = [{ model = \"near\", from_m = 50.0 }, { model = \"far\", from_m = 20.0 }]",
            "lods[1].from_m",
        ),
    ] {
        let wrong = format!(
            "\n[[records]]\nrecord = \"probe.looks:part/wrong\"\n[records.fields]\nname = \"Wrong\"\nkind = \"paint\"\n{line}\n"
        );
        match with(&wrong) {
            Err(why) if why.contains(field) => said.push(field),
            Err(why) => return Err(format!("`{line}` does not name `{field}`: {why}")),
            Ok(_) => return Err(format!("`{line}` was not refused")),
        }
    }
    let wanted = [None, None, Some(0), Some(0), Some(1)];
    check(
        paint == Some([0.9, 0.25, 0.2]) && bare.is_none() && seen == wanted,
        format!(
            "the paint of the bike is {paint:?}, and {bare:?} when its part is broken. The gun is drawn with the simpler models {seen:?}. Refused in {}",
            said.join(", ")
        ),
    )
}

/// Every reason why parts do not fit is named with its hardpoint.
fn misfits() -> Result<String, String> {
    let catalog = tuned()?;
    let vehicle = catalog.vehicle(InternId::of(COURIER)).ok_or("no courier")?;
    let part = |name: &str| format!("kjk.vehicles:part/{name}");
    let usual = &vehicle.record.loadout;
    let mut said = Vec::new();
    for (at, with, wanted) in [
        ("gun_left", Some(part("light_shield")), "kind"),
        ("utility_1", Some(part("light_shield")), "kind"),
        ("wing", Some(part("light_shield")), "no hardpoint"),
        ("gun_left", Some(part("none")), "no part record"),
        ("reactor", None, "needs a part"),
    ] {
        let mut parts = usual.clone();
        match with {
            Some(part) => parts.insert(at.into(), part),
            None => parts.remove(at),
        };
        let found = catalog.misfits(vehicle, &parts);
        let named = found
            .iter()
            .any(|misfit| misfit.hardpoint == at && misfit.says.contains(wanted));
        if !named {
            return Err(format!("{at} does not say `{wanted}`: {found:?}"));
        }
        said.push(at);
    }
    let fits = catalog.misfits(vehicle, usual).is_empty();
    let enough = catalog.short_of_power(vehicle, usual);
    let dark = catalog
        .loadout(InternId::of("probe.parts:loadout/dark"))
        .ok_or("no loadout")?;
    let short = catalog.short_of_power(vehicle, &dark.record.parts);
    check(
        fits && enough.is_none() && short.is_some(),
        format!(
            "refused in {}. The usual parts fit {fits}, and the mod's reactor gets the warning {short:?}",
            said.join(", ")
        ),
    )
}

/// A mod without code puts a booster into the bike. The bike gets faster, and its key
/// for boosting also starts the burst.
fn booster() -> Result<String, String> {
    let ride = |catalog: VehicleCatalog| -> Result<(CraftStats, f32), String> {
        let ground = BoxWorld::floor(3_000.0, 0.0, 1.0);
        let mut drive = Drive::with(BIKE, [0.0, 2.0, 0.9], false, (ground, catalog))?;
        drive.enter(0);
        drive.seated(0)?;
        let stats = drive.state()?.stats.ok_or("no stats")?;
        let start = drive.body()?.body.pos;
        drive.run(holding(ahead(1.0), vehicle_buttons::BOOST), 4.0);
        let way = crate::length(drive.body()?.body.pos.minus(start));
        Ok((stats, way))
    };
    let ((usual, slow), (tuned, fast)) = (ride(vehicles()?)?, ride(tuned()?)?);
    check(
        (tuned.top_speed - usual.top_speed - 12.0).abs() < 0.01
            && tuned.thrust[0] > usual.thrust[0] * 1.1
            && fast > slow * 1.15,
        format!(
            "{:.0} m/s instead of {:.0}, and {fast:.0} m in 4 s instead of {slow:.0}",
            tuned.top_speed, usual.top_speed
        ),
    )
}

/// A saved game goes on in the same way, and a client that runs ahead has the same
/// parts as the host.
fn goes_on() -> Result<String, String> {
    let mut fight = flight()?;
    let hot = |nth: u64| {
        let mut command = Command {
            buttons: sim::buttons::ATTACK,
            ..ahead(1.0)
        };
        if nth % 300 < 20 {
            command = holding(command, vehicle_buttons::SPECIAL);
        }
        if nth % 170 < 5 {
            command = holding(command, vehicle_buttons::POWER[(nth / 170 % 4) as usize]);
        }
        command
    };
    let tick = |fight: &mut Fight, nth| fight.drive.step(hot(nth), None);
    for nth in 0..200 {
        tick(&mut fight, nth);
    }
    let head = fight.drive.universe.to_head().encode();
    let head = UniverseHead::decode(&head).map_err(|error| error.to_string())?;
    let level = fight.drive.level.clone();
    let load = || {
        Universe::from_head(&head, |_| level.clone(), UniverseLoadPolicy::default())
            .map(|loaded| loaded.universe)
            .map_err(|error| error.to_string())
    };
    let (mut client, mut saved) = (load()?, load()?);
    let craft: SimId = fight.drive.craft;
    let parts = |universe: &mut Universe| -> Option<(Vec<FittedPart>, [u8; 4], CraftStats)> {
        let craft = universe.craft(craft)?;
        let systems = craft.systems?;
        Some((systems.parts, systems.pips, craft.stats?))
    };
    for nth in 200..1_200 {
        let own = tick(&mut fight, nth);
        let mut input = TickInput::default();
        input.insert(PLAYER, hot(nth));
        let step = saved.step(fight.drive.tick, &input, TICK_MS, StepReason::Authority);
        if step.universe_hash() != own.universe_hash() {
            return Err(format!("the loaded game differs in step {nth}"));
        }
        if nth < 260 {
            client.step(fight.drive.tick, &input, TICK_MS, StepReason::Predict);
            let (host, ahead) = (parts(&mut fight.drive.universe), parts(&mut client));
            if host.is_none() || host != ahead {
                return Err(format!(
                    "the client differs in step {nth}: {host:?} and {ahead:?}"
                ));
            }
        }
    }
    let names: Vec<&str> = Channel::ALL.map(Channel::name).to_vec();
    Ok(format!(
        "the same for 8 s with the power on {}, and a client has the same for 60 ticks",
        names.join(", ")
    ))
}

/// The probe group `parts and power`.
/// The damage of the gun `part` to a shield, to a part and to the hull in a second.
fn damage_a_second(catalog: &VehicleCatalog, part: InternId) -> Option<[f32; 3]> {
    let gun = catalog.part(part)?.record.gun.as_ref()?;
    let shot = catalog.shot(InternId::of(&gun.shot))?;
    let kind = catalog.damage_type(shot);
    let shares = kind.map_or([1_000; 3], |kind| {
        [
            kind.shield_thousandths,
            kind.part_thousandths,
            kind.hull_thousandths,
        ]
    });
    let whole = shot.record.damage as f32 / gun.interval_ms as f32;
    Some(shares.map(|share| whole * f32::from(share)))
}

/// An ion cannon is the better gun against shields and parts, and a laser cannon against the hull.
/// Every ship of kjk that has guns has one that destroys a hull.
fn guns_differ() -> Result<String, String> {
    let catalog = vehicles()?;
    let of = |name: &str| {
        let part = InternId::of(&format!("kjk.vehicles:part/{name}"));
        damage_a_second(&catalog, part).ok_or(format!("no gun {name}"))
    };
    let (ion, laser) = (of("light_ion_cannon")?, of("light_laser_cannon")?);
    let mut weak = Vec::new();
    for loadout in catalog.loadouts() {
        let (_, parts) = catalog.named(loadout.id).ok_or("no loadout")?;
        let guns =
            (parts.values()).filter_map(|part| damage_a_second(&catalog, InternId::of(part)));
        let hulls: Vec<f32> = guns.map(|[.., hull]| hull).collect();
        if !hulls.is_empty() && hulls.iter().all(|hull| *hull < 25.0) {
            weak.push((loadout.name.clone(), hulls));
        }
    }
    check(
        ion[0] >= 1.5 * laser[0]
            && ion[1] >= 1.5 * laser[1]
            && ion[2] <= laser[2] / 4.0
            && weak.is_empty(),
        format!(
            "in a second the light ion cannon does {ion:?} points of damage to a shield, a part and the hull, and the light laser cannon {laser:?}. Ships that cannot destroy a hull: {weak:?}"
        ),
    )
}

/// Every part of kjk except paint has a mass, and every shot names its kind of damage.
fn nothing_is_missing() -> Result<String, String> {
    let catalog = vehicles()?;
    let mut wrong = Vec::new();
    let mut count = 0;
    for part in catalog.parts() {
        count += 1;
        if part.record.kind != "paint" && part.record.mass_kg <= 0.0 {
            wrong.push(format!("{} has no mass", part.name));
        }
        let shot = (part.record.gun.as_ref()).map(|gun| gun.shot.as_str());
        let shot = shot.and_then(|shot| catalog.shot(InternId::of(shot)));
        if shot.is_some_and(|shot| catalog.damage_type(shot).is_none()) {
            wrong.push(format!("the shot of {} has no kind of damage", part.name));
        }
    }
    check(
        count > 20 && wrong.is_empty(),
        format!("{count} parts. Wrong: {wrong:?}"),
    )
}

pub fn probes() -> Checks {
    vec![
        (
            "the light ion cannon and the light laser cannon",
            guns_differ(),
        ),
        (
            "the parts and the shots of kjk are complete",
            nothing_is_missing(),
        ),
        ("the parts share the power", shares_power()),
        ("a key gives a channel more power", presets()),
        ("the guns fire faster with more power", guns_are_faster()),
        ("a gun that is too hot stops", gets_hot()),
        ("a ship with one engine turns by itself", engine_loss()),
        ("a crafted part keeps what it got by chance", rolls()),
        ("the cargo and the pilot change a ship", crew_and_cargo()),
        ("the afterburner burns and rests", afterburner()),
        ("an overcharged shield charges at once", overcharge()),
        ("a cloak hides a ship", cloak()),
        ("chaff leads missiles astray", chaff()),
        ("the console changes the parts", refits()),
        ("the parts stop by their priority", priority()),
        ("the records of parts say how they look", looks()),
        ("parts that do not fit are refused", misfits()),
        ("a mod puts a booster into the bike", booster()),
        ("a loaded game and a client have the same parts", goes_on()),
    ]
}
