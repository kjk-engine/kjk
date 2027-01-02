//! Checks of guided missiles: how a launcher gets a lock, how a missile follows its
//! target, and that everybody sees the same.

use std::sync::Arc;

use collision::BoxWorld;
use record::{ContentRecords, parse_record_toml};
use sim::action::{Action, CraftOrder};
use sim::notice::Notice;
use sim::probe::{Checks, check};
use sim::{
    Command, Snapshot, StepReason, TickInput, Universe, UniverseHead, UniverseLoadPolicy,
    WorldConfig, buttons,
};
use sim_core::universe::{CellFrame, CellKind};
use sim_core::{CellId, CraftPos, InternId, SimId};
use sim_world::combat::sheet::factions;
use sim_world::craft::{
    Contact, CraftBody, CraftMissile, CraftPilot, CraftState, MAX_MISSILES, RigidState, SeatState,
    Tow, vehicle_buttons,
};
use vehicle_api::records::GuidanceRecord;

use crate::docks::{DOCK_FRONT, GAP_M, Voyage, level_of};
use crate::guns::{Fight, WHOLE, put_as};
use crate::parts::refit;
use crate::sensors::moved;
use crate::tows::{line_part, ruin};
use crate::turrets::{TOP, aboard};
use crate::{
    CELL, COURIER, Drive, PLAYER, TICK_MS, TICKS_A_SECOND, checked, holding, length, vehicles,
};

const REGULAR: &str = "kjk.vehicles:pilot/regular";
const MISSILE: &str = "kjk.vehicles:shot/concussion_missile";
const FRIGATE: &str = "kjk.vehicles:vehicle/frigate";
const CAPTAIN: &str = "kjk.vehicles:pilot/captain";
const JAMMER: &str = "kjk.vehicles:part/jammer";

/// A courier with a jammer in the place of its chaff launcher.
const JAMMING: &str = r#"
schema = 1

[[records]]
record = "kjk.vehicles:vehicle/courier"
[records.fields.loadout]
utility_1 = "kjk.vehicles:part/jammer"
"#;

/// The player holds the button of the missiles.
fn launching() -> Command {
    Command {
        buttons: buttons::ALT_ATTACK,
        ..Command::default()
    }
}

/// Switches the launchers of `craft` on again.
pub(crate) fn arm(fight: &mut Fight, craft: SimId) -> Result<(), String> {
    let catalog = fight.drive.level.vehicles().clone();
    let cell = (fight.drive.universe.cell_mut(CELL)).ok_or("no cell")?;
    cell.sim_mut().change_craft(craft, |craft| {
        for part in craft.systems.iter_mut().flat_map(|own| &mut own.parts) {
            let gun = catalog.gun(part.part);
            part.on |= gun.is_some_and(|gun| gun.shot.record.guidance.is_some());
        }
    });
    Ok(())
}

/// The player in an armed courier. `change` are records on top of those of kjk.
fn fight(change: Option<&str>) -> Result<Fight, String> {
    let mut own = Vec::new();
    if let Some(text) = change {
        own.push((
            "probe.missiles".to_string(),
            parse_record_toml(text, "probe.rec.toml")?,
        ));
    }
    let records: ContentRecords = vehicle_builtin::records()?.with(&own)?;
    let drive = Drive::on_foot(BoxWorld::new(), checked(&records)?, true)?;
    let mut fight = Fight::with(drive, WHOLE)?;
    let own = fight.drive.craft;
    arm(&mut fight, own)?;
    Ok(fight)
}

fn guidance(fight: &Fight) -> Result<GuidanceRecord, String> {
    let catalog = fight.drive.catalog();
    let shot = catalog.shot(InternId::of(MISSILE)).ok_or("no missile")?;
    catalog.guidance(shot).cloned().ok_or("no guidance".into())
}

/// The pilot's seat of the player's ship.
pub(crate) fn seat(fight: &mut Fight) -> Result<SeatState, String> {
    let seats = fight.drive.state()?.seats.ok_or("no seats")?;
    seats.0.first().copied().ok_or("no seat".into())
}

/// The missiles of the cell.
fn missiles(snapshot: &Snapshot) -> Vec<(SimId, CraftMissile, &CraftState)> {
    (snapshot.crafts.iter())
        .filter_map(|(id, craft)| Some((*id, craft.missile?, craft)))
        .collect()
}

/// Runs until the lock is complete, and says how long that took.
fn locked(fight: &mut Fight, most_s: f32) -> Result<Option<f32>, String> {
    let needed = guidance(fight)?.lock_ms;
    for tick in 0..(most_s * TICKS_A_SECOND as f32) as u64 {
        let seat = seat(fight)?;
        if seat.lock.is_some() && seat.lock_ms >= needed {
            return Ok(Some(tick as f32 / TICKS_A_SECOND as f32));
        }
        fight.drive.step(Command::default(), None);
    }
    Ok(None)
}

/// What became of a missile.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Flown {
    /// How many points the target lost.
    damage: i32,
    /// How long it flew.
    seconds: f32,
    /// How close it came to the middle of the target.
    closest: f32,
    /// Whether it still had its target at the end.
    follows: bool,
}

/// Fires one missile and runs until it is gone. In each tick `each` gets the number
/// of the tick since then.
fn fired(
    fight: &mut Fight,
    target: SimId,
    mut each: impl FnMut(&mut Fight, u64) -> Result<(), String>,
) -> Result<Flown, String> {
    let hull = fight.hull(target)?;
    fight.drive.step(launching(), None);
    if missiles(&fight.drive.snapshot()?).len() != 1 {
        return Err("the launcher fired no missile".into());
    }
    let mut flown = Flown {
        damage: 0,
        seconds: 0.0,
        closest: f32::MAX,
        follows: true,
    };
    for tick in 0.. {
        each(fight, tick)?;
        fight.drive.step(Command::default(), None);
        let snapshot = fight.drive.snapshot()?;
        let there = (snapshot.crafts.iter())
            .find(|(id, _)| *id == target)
            .and_then(|(_, craft)| Some(craft.body?.body.pos))
            .ok_or("the target is gone")?;
        let missiles = missiles(&snapshot);
        let Some((_, missile, craft)) = missiles.first() else {
            break;
        };
        let at = craft.body.ok_or("the missile has no body")?.body;
        flown.seconds = tick as f32 / TICKS_A_SECOND as f32;
        flown.closest = flown.closest.min(length(at.pos.minus(there)));
        flown.follows = missile.target == Some(target);
    }
    flown.damage = hull - fight.hull(target)?;
    Ok(flown)
}

fn damage(fight: &Fight) -> Result<i32, String> {
    let shot = fight.drive.catalog().shot(InternId::of(MISSILE));
    Ok(i32::from(shot.ok_or("no missile")?.record.damage))
}

/// The lock takes as long as the record says. There is none on a craft that is too
/// far to the side, too far away or on the own side.
fn locks() -> Result<String, String> {
    let mut fight = fight(None)?;
    let own = guidance(&fight)?;
    let craft = fight.target(COURIER, [1_000.0, 0.0, 0.0], 0.0, [0.0; 3])?;
    let took = locked(&mut fight, 5.0)?.ok_or("there is no lock on a ship in front")?;
    let on = seat(&mut fight)?.lock;
    let mut lost = Vec::new();
    let (sin, cos) = collision::trig::sin_cos_deg(own.lock_deg + 1.0);
    for at in [
        [1_000.0 * cos, 1_000.0 * sin, 0.0],
        [own.lock_m + 60.0, 0.0, 0.0],
        [-1_000.0, 0.0, 0.0],
    ] {
        moved(&mut fight, craft, at)?;
        fight.wait(f32::from(own.lock_ms) / 1_000.0);
        lost.push(seat(&mut fight)?.lock.is_none());
        moved(&mut fight, craft, [1_000.0, 0.0, 0.0])?;
        locked(&mut fight, 5.0)?.ok_or("the lock does not come back")?;
    }
    let wanted = f32::from(own.lock_ms) / 1_000.0;
    // The sensors look around ten times a second.
    check(
        on == Some(craft) && (wanted..wanted + 0.15).contains(&took) && lost == [true; 3],
        format!(
            "the lock took {took:.2} s of {wanted:.2} s, and it was lost to the side, far away and behind: {lost:?}"
        ),
    )
}

/// Other parts for a courier, without a launcher.
const GUNS_ONLY: &str = r#"
schema = 1

[[records]]
record = "probe.missiles:loadout/guns"
[records.fields]
name = "Guns only"
vehicle = "kjk.vehicles:vehicle/courier"
[records.fields.parts]
reactor = "kjk.vehicles:part/small_reactor"
engine_left = "kjk.vehicles:part/ion_engine"
engine_right = "kjk.vehicles:part/ion_engine"
gun_left = "kjk.vehicles:part/light_laser_cannon"
gun_right = "kjk.vehicles:part/light_laser_cannon"
"#;

/// The time for which a target was in front of the guns does not count for a missile. The launcher
/// was switched off until then, or the ship gets its first launcher.
fn guns_lock_no_missile() -> Result<String, String> {
    let mut said = Vec::new();
    for is_new in [false, true] {
        let catalog = crate::with_a_mod("probe.missiles", GUNS_ONLY)?;
        let mut fight = Fight::among_vehicles(catalog)?;
        let own = fight.drive.craft;
        if is_new {
            refit(&mut fight, "probe.missiles:loadout/guns")?;
        }
        let ship = fight.target(COURIER, [1_000.0, 0.0, 0.0], 0.0, [0.0; 3])?;
        fight.wait(4.0);
        let before = seat(&mut fight)?;
        if is_new {
            refit(&mut fight, COURIER)?;
        } else {
            arm(&mut fight, own)?;
        }
        fight.drive.step(launching(), None);
        let snapshot = fight.drive.snapshot()?;
        let fired = missiles(&snapshot);
        let targets: Vec<Option<SimId>> = fired.iter().map(|(_, own, _)| own.target).collect();
        let wanted = f32::from(guidance(&fight)?.lock_ms) / 1_000.0;
        let took = locked(&mut fight, 5.0)?.ok_or("the lock is never complete")?;
        let says = format!(
            "with {} the guns had {:?} as their target for {} ms, the first missile had the targets {targets:?}, and the lock took {took:.2} s of {wanted:.2} s",
            ["a launcher that was off", "a new launcher"][usize::from(is_new)],
            before.lock,
            before.lock_ms
        );
        if before.lock != Some(ship) || targets != [None] || took < wanted - 0.1 {
            return Err(says);
        }
        said.push(says);
    }
    Ok(said.join(". "))
}

/// The key picks one craft after another.
fn picks_the_next() -> Result<String, String> {
    let mut fight = fight(None)?;
    let mut crafts = Vec::new();
    for aside in [20.0, -60.0, 100.0] {
        crafts.push(fight.target(COURIER, [1_000.0, aside, 0.0], 0.0, [0.0; 3])?);
    }
    fight.wait(0.2);
    let mut found = vec![seat(&mut fight)?.lock];
    let next = holding(Command::default(), vehicle_buttons::NEXT_TARGET);
    for _ in 0..3 {
        // The key is held for longer than one tick, and it counts once.
        for _ in 0..12 {
            fight.drive.step(next, None);
        }
        fight.drive.step(Command::default(), None);
        found.push(seat(&mut fight)?.lock);
    }
    let wanted = [crafts[0], crafts[1], crafts[2], crafts[0]].map(Some);
    check(
        found == wanted,
        format!(
            "the key goes from {:?} to {:?}, {:?} and {:?}",
            found[0], found[1], found[2], found[3]
        ),
    )
}

/// The key for the target at the crosshair locks on the ship that is closest to it, and it stays on
/// that ship when the player presses it again.
fn picks_the_aimed_one() -> Result<String, String> {
    let mut fight = fight(None)?;
    let mut crafts = Vec::new();
    for aside in [20.0, -60.0, 100.0] {
        crafts.push(fight.target(COURIER, [1_000.0, aside, 0.0], 0.0, [0.0; 3])?);
    }
    fight.wait(0.2);
    let mut found = Vec::new();
    for button in [
        vehicle_buttons::NEXT_TARGET,
        vehicle_buttons::TARGET_LOCK,
        vehicle_buttons::TARGET_LOCK,
    ] {
        for _ in 0..12 {
            fight.drive.step(holding(Command::default(), button), None);
        }
        fight.drive.step(Command::default(), None);
        let own = seat(&mut fight)?;
        found.push((own.lock, own.lock_ms));
    }
    let [other, aimed, again] = [found[0], found[1], found[2]];
    check(
        other.0 == Some(crafts[1])
            && [aimed.0, again.0] == [Some(crafts[0]); 2]
            && again.1 > aimed.1,
        format!(
            "after the ship beside it, the key locks on the one at the crosshair and goes on for {} ms and {} ms",
            aimed.1, again.1
        ),
    )
}

/// The records with another way to follow a target.
fn pursuing(pursuit: &str) -> String {
    format!(
        "schema = 1\n[[records]]\nrecord = \"kjk.vehicles:guidance/seeker\"\n[records.fields]\npursuit = \"{pursuit}\"\n"
    )
}

/// A missile with a lock hits a ship that crosses its way, with each of the three
/// ways to follow it. One without a lock misses the same ship.
fn follows() -> Result<String, String> {
    let mut said = Vec::new();
    for pursuit in ["pure", "lead", "proportional"] {
        let mut fight = fight(Some(&pursuing(pursuit)))?;
        let craft = fight.target(COURIER, [1_200.0, -200.0, 60.0], 90.0, [0.0, 200.0, 0.0])?;
        locked(&mut fight, 2.5)?.ok_or("there is no lock")?;
        let flown = fired(&mut fight, craft, |_, _| Ok(()))?;
        if flown.damage != damage(&fight)? {
            return Err(format!(
                "a missile that follows by `{pursuit}` missed: {flown:?}"
            ));
        }
        said.push(format!("{pursuit} {:.2} s", flown.seconds));
    }
    let mut fight = fight(None)?;
    let craft = fight.target(COURIER, [1_200.0, -200.0, 60.0], 90.0, [0.0, 200.0, 0.0])?;
    fight.wait(0.3);
    let blind = fired(&mut fight, craft, |_, _| Ok(()))?;
    let life = fight
        .drive
        .catalog()
        .shot(InternId::of(MISSILE))
        .ok_or("no missile")?;
    let life = life.record.life_ms as f32 / 1_000.0;
    check(
        blind.damage == 0 && !blind.follows && (blind.seconds - life).abs() < 0.1,
        format!(
            "hit after {}. Without a lock it passed the ship at {:.0} m and was gone after {:.1} s",
            said.join(", "),
            blind.closest,
            blind.seconds
        ),
    )
}

/// A missile turns no faster than its record says. A ship that gets behind it is
/// lost.
fn loses_its_target() -> Result<String, String> {
    // This way to follow a ship always turns as fast as the missile can.
    let mut fight = fight(Some(&pursuing("pure")))?;
    let own = guidance(&fight)?;
    let craft = fight.target(COURIER, [1_500.0, 0.0, 0.0], 0.0, [0.0; 3])?;
    locked(&mut fight, 3.0)?.ok_or("there is no lock")?;
    let mut last: Option<[f32; 3]> = None;
    let mut fastest = 0.0_f32;
    let flown = fired(&mut fight, craft, |fight, tick| {
        // The ship jumps to the side when the missile is a third of the way there, and later
        // behind it.
        match tick {
            100 => moved(fight, craft, [1_500.0, 700.0, 0.0])?,
            200 => moved(fight, craft, [-3_000.0, 0.0, 0.0])?,
            _ => {}
        }
        let snapshot = fight.drive.snapshot()?;
        let vel = (missiles(&snapshot).first())
            .and_then(|(.., craft)| Some(craft.body?.body.vel))
            .ok_or("the missile is gone early")?;
        if let Some(last) = last {
            let cos = sim_core::math::dot(last, vel) / (length(last) * length(vel));
            let turned = f64::from(cos.clamp(-1.0, 1.0)).acos().to_degrees() as f32;
            fastest = fastest.max(turned / TICK_MS as f32 * 1_000.0);
        }
        last = Some(vel);
        Ok(())
    })?;
    check(
        // The arc cosine of such small angles is not exact.
        (own.turn_deg_s * 0.9..own.turn_deg_s * 1.1).contains(&fastest)
            && flown.damage == 0
            && !flown.follows,
        format!(
            "it turned with up to {fastest:.0} degrees per second and lost the ship behind it: {flown:?}"
        ),
    )
}

/// The player sees the others 250 ms late, and locks a missile on the ship where the
/// player sees it.
fn locks_the_past() -> Result<String, String> {
    let run = |lag_ms: u16| -> Result<[bool; 2], String> {
        let mut fight = fight(None)?;
        let own = guidance(&fight)?;
        fight.drive.lag_ms = lag_ms;
        // At 1,000 m the ship is 250 m further on after 250 ms, and the edge of the
        // launcher's sight is at 212 m.
        let edge = 1_000.0 * {
            let (sin, cos) = collision::trig::sin_cos_deg(own.lock_deg);
            sin / cos
        };
        let craft = fight.target(COURIER, [1_000.0, -900.0, 0.0], 90.0, [0.0, 1_000.0, 0.0])?;
        let mut seen = [false; 2];
        for _ in 0..2 * TICKS_A_SECOND {
            fight.drive.step(Command::default(), None);
            let body = (fight.drive.universe.craft(craft)).and_then(|craft| craft.body);
            let aside =
                body.ok_or("the ship is gone")?.body.pos.metres_f32()[1] - fight.middle()?[1];
            let seat = seat(&mut fight)?;
            let is_on = seat.lock == Some(craft) && seat.lock_ms > 0;
            // Where the ship is now, and where the player sees it.
            let late = aside - f32::from(lag_ms);
            if (-edge + 30.0..-edge + 60.0).contains(&aside) {
                seen[0] |= is_on;
            }
            if (-edge + 60.0..edge - 30.0).contains(&late) {
                seen[1] |= is_on;
            }
        }
        Ok(seen)
    };
    let (still, late) = (run(0)?, run(250)?);
    check(
        still == [true, true] && late == [false, true],
        format!(
            "at the edge now: {} without a delay and {} with 250 ms. Where the player sees the ship: {} and {}",
            still[0], late[0], still[1], late[1]
        ),
    )
}

/// An enemy pilot locks missiles on the player's ship and fires them.
fn pilots_fire() -> Result<String, String> {
    let mut fight = fight(None)?;
    let middle = fight.middle()?;
    let at = [middle[0] + 2_600.0, middle[1], middle[2]];
    let hunter = put_as(&mut fight.drive, COURIER, at, (180.0, [0.0; 3]), |craft| {
        let pilot = CraftPilot::new(InternId::of(REGULAR), factions::HOSTILE_1);
        craft.pilot = Some(pilot);
    })?;
    let own = fight.drive.craft;
    let mut seen: Vec<SimId> = Vec::new();
    let mut aimed = true;
    for _ in 0..12 * TICKS_A_SECOND {
        fight.drive.step(Command::default(), None);
        for (id, missile, _) in missiles(&fight.drive.snapshot()?) {
            if missile.shooter == hunter && !seen.contains(&id) {
                seen.push(id);
                aimed &= missile.target == Some(own);
            }
        }
    }
    check(
        !seen.is_empty() && aimed,
        format!(
            "{} missiles in 12 s, all of them with a lock {aimed}",
            seen.len()
        ),
    )
}

/// A cell has room for so many missiles. A launcher waits until there is room again.
fn waits_for_room() -> Result<String, String> {
    let run = |others: usize| -> Result<[usize; 2], String> {
        let mut fight = fight(None)?;
        let middle = fight.middle()?;
        let own = fight.drive.craft;
        let start_ms = fight.drive.snapshot()?.time_ms;
        let kind = InternId::of(MISSILE);
        let life_ms = (fight.drive.catalog().shot(kind)).ok_or("no missile")?;
        let life_ms = life_ms.record.life_ms;
        for nth in 0..others {
            let at = [middle[0], middle[1] + 50.0 + 5.0 * nth as f32, middle[2]];
            let at = CraftPos::from_metres(at.map(f64::from)).ok_or("too far away")?;
            let body = RigidState {
                vel: [0.0, 100.0, 0.0],
                ..RigidState::at(at, vehicle_api::turned([0.0; 3]))
            };
            let missile = CraftMissile {
                shooter: own,
                gun: 0,
                gunner: None,
                target: None,
                part: None,
                start_ms,
            };
            let state = CraftState {
                body: Some(CraftBody::new(kind, InternId::NONE, body)),
                missile: Some(missile),
                ..CraftState::default()
            };
            (fight.drive.universe.spawn_craft_in_cell(CELL, &state))
                .ok_or("no number for a missile")?;
        }
        fight.drive.step(launching(), None);
        let first = missiles(&fight.drive.snapshot()?).len();
        // The button stays down until the others are gone.
        for _ in 0..u64::from(life_ms) / u64::from(TICK_MS) + 5 {
            fight.drive.step(launching(), None);
        }
        let last = fight.drive.snapshot()?;
        let last = missiles(&last);
        let fresh = |missile: &CraftMissile| missile.start_ms > start_ms + 1_000;
        let fresh = last.iter().filter(|(_, missile, _)| fresh(missile)).count();
        Ok([first, fresh])
    };
    let (almost, full) = (run(MAX_MISSILES - 1)?, run(MAX_MISSILES)?);
    check(
        almost[0] == MAX_MISSILES && full == [MAX_MISSILES, 1],
        format!(
            "with {} others there are {} missiles after the shot. With {MAX_MISSILES} others there are {}, and {} was fired when those were gone",
            MAX_MISSILES - 1,
            almost[0],
            full[0],
            full[1]
        ),
    )
}

/// A saved game goes on in the same way with a missile in the air, and a client that
/// runs ahead leaves the missiles where the host said.
fn goes_on() -> Result<String, String> {
    let mut fight = fight(None)?;
    let craft = fight.target(COURIER, [1_800.0, -100.0, 0.0], 90.0, [0.0, 60.0, 10.0])?;
    locked(&mut fight, 3.0)?.ok_or("there is no lock")?;
    fight.drive.step(launching(), None);
    fight.wait(0.5);
    let before = fight.drive.snapshot()?;
    let head = fight.drive.universe.to_head().encode();
    let level = fight.drive.level.clone();
    let head = UniverseHead::decode(&head).map_err(|error| error.to_string())?;
    let load = || {
        Universe::from_head(&head, |_| level.clone(), UniverseLoadPolicy::default())
            .map(|loaded| loaded.universe)
            .map_err(|error| error.to_string())
    };
    let mut input = TickInput::default();
    input.insert(PLAYER, launching());
    let mut client = load()?;
    for ahead in 1..=20 {
        client.step(
            fight.drive.tick + ahead,
            &input,
            TICK_MS,
            StepReason::Predict,
        );
    }
    let there = client.cell_mut(CELL).ok_or("no cell")?.snapshot();
    let place = |snapshot: &Snapshot| -> Vec<_> {
        (missiles(snapshot).iter())
            .map(|(id, _, craft)| (*id, craft.body.map(|body| body.body)))
            .collect()
    };
    let stays = place(&there) == place(&before);
    let mut saved = load()?;
    let hull = fight.hull(craft)?;
    let mut input = TickInput::default();
    input.insert(PLAYER, Command::default());
    for _ in 0..6 * TICKS_A_SECOND {
        let own = fight.drive.step(Command::default(), None);
        let step = saved.step(fight.drive.tick, &input, TICK_MS, StepReason::Authority);
        if step.universe_hash() != own.universe_hash() {
            return Err(format!(
                "the loaded game differs in tick {}",
                fight.drive.tick
            ));
        }
    }
    let lost = hull - fight.hull(craft)?;
    check(
        stays && place(&before).len() == 1 && lost == damage(&fight)?,
        format!(
            "the same for 6 s until the missile took {lost} points, and a client left it alone {stays}"
        ),
    )
}

/// A ship that begins a fast flight or a jump leaves its cell. The missile behind it has no target
/// then. It flies straight on until its time is over, also when the ship comes back.
fn target_leaves() -> Result<String, String> {
    const ELSEWHERE: CellId = CellId(9);
    let mut fight = Fight::in_the_void()?;
    let own = fight.drive.craft;
    arm(&mut fight, own)?;
    let frame = CellFrame::root(ELSEWHERE).of_kind(CellKind::Space);
    let config = WorldConfig {
        seats: 0,
        ..WorldConfig::one_seat()
    };
    let level = fight.drive.level.clone();
    (fight.drive.universe)
        .activate_cell(ELSEWHERE, frame, level, config)
        .map_err(|why| format!("{why:?}"))?;
    // It crosses the way of the missile, which therefore turns all the time.
    let craft = fight.target(COURIER, [1_500.0, -200.0, 40.0], 90.0, [0.0, 90.0, 5.0])?;
    locked(&mut fight, 3.0)?.ok_or("there is no lock")?;
    fight.drive.step(launching(), None);
    type Seen = Option<(Option<SimId>, [f32; 3])>;
    let state = |fight: &mut Fight| -> Result<Seen, String> {
        let snapshot = fight.drive.snapshot()?;
        let first = missiles(&snapshot).first().map(|(_, missile, craft)| {
            let vel = craft.body.map_or([0.0; 3], |craft| craft.body.vel);
            (missile.target, vel)
        });
        Ok(first)
    };
    fight.drive.run(Command::default(), 0.8);
    let before = state(&mut fight)?.ok_or("the launcher fired no missile")?;
    fight.drive.run(Command::default(), 0.2);
    let after = state(&mut fight)?.ok_or("the missile is gone early")?;
    let goes = |fight: &mut Fight, from, to| fight.drive.universe.rehome_entity(craft, from, to);
    if !goes(&mut fight, CELL, ELSEWHERE) {
        return Err("the ship does not leave".into());
    }
    fight.drive.run(Command::default(), 0.1);
    let alone = state(&mut fight)?.ok_or("the missile ended with its target")?;
    if !goes(&mut fight, ELSEWHERE, CELL) {
        return Err("the ship does not come back".into());
    }
    fight.drive.run(Command::default(), 0.4);
    let later = state(&mut fight)?.ok_or("the missile ended too early")?;
    let mut seconds = 1.5;
    while state(&mut fight)?.is_some() && seconds < 60.0 {
        fight.drive.run(Command::default(), 0.5);
        seconds += 0.5;
    }
    check(
        before.0 == Some(craft)
            && before.1 != after.1
            && alone.0.is_none()
            && later.0.is_none()
            && later.1 == alone.1
            && seconds < 60.0,
        format!(
            "it turned from {:.1?} to {:.1?} m/s behind the ship. Without the ship it had the target {:?} and flew with {:.1?} m/s, and 0.4 s after the ship had come back it had the target {:?} and flew with {:.1?} m/s. It ended after {seconds} s",
            before.1, after.1, alone.0, alone.1, later.0, later.1
        ),
    )
}

/// The origin of the cell moves while a missile follows a ship. It hits at the same
/// time as without that.
fn origin_moves() -> Result<String, String> {
    let run = |moves: bool| -> Result<Flown, String> {
        let mut fight = Fight::in_the_void()?;
        let own = fight.drive.craft;
        arm(&mut fight, own)?;
        let craft = fight.target(COURIER, [1_500.0, -200.0, 40.0], 90.0, [0.0, 90.0, 5.0])?;
        locked(&mut fight, 3.0)?.ok_or("there is no lock")?;
        fired(&mut fight, craft, |fight, tick| {
            if moves && [40, 150, 220].contains(&tick) {
                fight.drive.universe.rebase_frame(CELL, [40, -25, 7])?;
            }
            Ok(())
        })
    };
    let (still, moved) = (run(false)?, run(true)?);
    check(
        still.damage > 0 && still.damage == moved.damage && still.seconds == moved.seconds,
        format!("{still:?} without a move and {moved:?} with three"),
    )
}

/// What a fight at a station had in one of its ticks, and how it went on.
#[derive(Debug, Default, PartialEq)]
struct Course {
    /// The hull and the shields of each craft after every tick.
    points: Vec<Vec<(SimId, i32, [i32; 4])>>,
    /// The lock of every seat after every tick.
    locks: Vec<Vec<(Option<SimId>, u16)>>,
}

/// How much was going on in a fight.
#[derive(Debug, Default)]
struct Busy {
    /// Ticks in which the origin moved.
    moves: u32,
    /// How many of these had the ship at its port, shots of a late player, a
    /// missile with a target and a wreck in tow in them.
    with_all: u32,
    /// How often a craft lost points.
    hits: u32,
}

/// The player's ship is at a port of a station that turns. The player sees the
/// others late and fires guns and missiles at a ship that passes. Two enemy pilots
/// attack with guns and missiles, and one of them has a wreck in tow.
fn fight_at_station(moves: bool) -> Result<(Course, Busy), String> {
    let catalog = Arc::new(vehicles()?);
    let void = level_of("void", BoxWorld::new(), &catalog);
    let drive = Drive::in_level(void, true)?;
    let mut voyage = Voyage::from_drive(drive, GAP_M, 0.0)?;
    voyage.dock()?;
    let (station, drive) = (voyage.station, voyage.drive);
    let mut fight = Fight { drive };
    let own = fight.drive.craft;
    let middle = fight.middle()?;
    let place = |at: [f32; 3]| std::array::from_fn(|axis| middle[axis] + at[axis]);
    // The ship looks along +Y.
    let passes = (0.0, [80.0, 0.0, 0.0]);
    put_as(
        &mut fight.drive,
        COURIER,
        place([-900.0, 900.0, 30.0]),
        passes,
        |_| {},
    )?;
    let still = (0.0, [0.0; 3]);
    let behind = place([1_620.0, 300.0, -250.0]);
    let wreck = put_as(&mut fight.drive, COURIER, behind, still, ruin)?;
    for (at, yaw, tows) in [
        ([700.0, 1_900.0, 200.0], -110.0, false),
        ([1_500.0, 300.0, -250.0], 180.0, true),
    ] {
        put_as(
            &mut fight.drive,
            COURIER,
            place(at),
            (yaw, [0.0; 3]),
            |craft| {
                let pilot = CraftPilot::new(InternId::of(REGULAR), factions::HOSTILE_1);
                craft.pilot = Some(pilot);
                if tows {
                    craft.tow = Some(Tow { craft: wreck });
                    let parts = craft.systems.iter_mut().map(|own| &mut own.parts);
                    parts.for_each(|parts| parts.push(line_part()));
                }
            },
        )?;
    }
    fight.drive.lag_ms = 250;
    let command = Command {
        buttons: buttons::ATTACK | buttons::ALT_ATTACK,
        ..Command::default()
    };
    let (mut course, mut busy) = (Course::default(), Busy::default());
    for tick in 0..25 * TICKS_A_SECOND {
        fight.drive.step(command, None);
        let snapshot = fight.drive.snapshot()?;
        let ships = || {
            snapshot
                .crafts
                .iter()
                .filter(|(_, craft)| craft.missile.is_none())
        };
        let points: Vec<_> = ships()
            .filter_map(|(id, craft)| {
                let systems = craft.systems.as_ref()?;
                Some((*id, systems.hull, systems.shields))
            })
            .collect();
        #[allow(clippy::type_complexity)]
        let lost = |(old, new): (&(SimId, i32, [i32; 4]), &(SimId, i32, [i32; 4]))| {
            new.1 < old.1 || (0..4).any(|side| new.2[side] < old.2[side])
        };
        if let Some(last) = course.points.last() {
            busy.hits += last.iter().zip(&points).filter(|both| lost(*both)).count() as u32;
        }
        course.points.push(points);
        let seats = ships().filter_map(|(_, craft)| craft.seats.as_ref());
        let locks = seats.flat_map(|seats| seats.0.iter().map(|seat| (seat.lock, seat.lock_ms)));
        course.locks.push(locks.collect());
        if tick % 20 != 0 {
            continue;
        }
        busy.moves += 1;
        let docked = ships()
            .find(|(id, _)| *id == own)
            .and_then(|(_, craft)| craft.body);
        let is_docked =
            docked.is_some_and(|body| body.contact == Contact::Docked(station, DOCK_FRONT));
        let follows = (missiles(&snapshot).iter()).any(|(_, missile, _)| missile.target.is_some());
        let is_late = snapshot.shots.iter().any(|shot| shot.lag_ms > 0);
        let tows = ships().any(|(_, craft)| craft.tow.is_some());
        busy.with_all += u32::from(is_docked && follows && is_late && tows);
        if moves {
            let to = [[40, -25, 7], [-31, 12, -9], [-9, 13, 2]][(tick / 20 % 3) as usize];
            fight.drive.universe.rebase_frame(CELL, to)?;
        }
    }
    Ok((course, busy))
}

/// Experiment E8 of the design. The origin of a cell moves again and again while
/// everything that has a place in a fight is there. No hit and no lock changes.
fn origin_moves_in_a_fight() -> Result<String, String> {
    let ((still, busy), (moved, _)) = (fight_at_station(false)?, fight_at_station(true)?);
    let differs = (still.points.iter().zip(&moved.points))
        .position(|(still, moved)| still != moved)
        .or_else(|| (still.locks.iter().zip(&moved.locks)).position(|(own, other)| own != other));
    if let Some(tick) = differs {
        return Err(format!(
            "the fights differ from tick {tick} on: {:?} and {:?}, {:?} and {:?}",
            still.points[tick], moved.points[tick], still.locks[tick], moved.locks[tick]
        ));
    }
    check(
        busy.hits >= 20 && busy.with_all >= 10,
        format!(
            "the same {} hits in 25 s with {} moves of the origin, and {} of them had a docked ship, late shots, a missile with a target and a wreck in tow",
            busy.hits, busy.moves, busy.with_all
        ),
    )
}

/// How whole the part in `hardpoint` of a craft is, in thousandths, and how long it still waits.
fn part_of(fight: &mut Fight, craft: SimId, hardpoint: &str) -> Result<(u16, u16), String> {
    let systems = fight.systems(craft)?;
    let mut parts = systems.parts.iter();
    let part = parts.find(|part| part.hardpoint == InternId::of(hardpoint));
    let part = part.ok_or_else(|| format!("there is no part in `{hardpoint}`"))?;
    Ok((part.integrity, part.wait_ms))
}

/// A missile flies to the part that the player chose, and no longer when that part is destroyed.
/// The player can choose only a part that a shot can hit, on a ship that the missiles are locked
/// on.
fn aims_at_a_part() -> Result<String, String> {
    let aims = |fight: &mut Fight, part: Option<&str>| {
        fight.drive.notices();
        let hardpoint = part.map(InternId::of);
        let order = Action::OrderCraft(CraftOrder::Aim { hardpoint });
        fight.drive.step(Command::default(), Some(order));
        !fight.drive.notices().contains(&Notice::CannotUse)
    };
    let mut said = Vec::new();
    let mut left = Vec::new();
    for part in [None, Some("jammer")] {
        let mut fight = fight(None)?;
        // The ship shows its side. The jammer is on its hull, 58 m behind its middle.
        let ship = fight.target(FRIGATE, [1_000.0, 0.0, -100.0], 90.0, [0.0; 3])?;
        let early = aims(&mut fight, Some("jammer"));
        locked(&mut fight, 5.0)?.ok_or("there is no lock on the frigate")?;
        let wrong = ["airlock", "nothing"].map(|part| aims(&mut fight, Some(part)));
        let right = aims(&mut fight, part);
        let chosen = seat(&mut fight)?.part;
        if early || wrong != [false; 2] || !right || chosen != part.map(InternId::of) {
            return Err(format!(
                "without a lock the order for the jammer was taken: {early}. With one, the orders for an airlock and for nothing were taken: {wrong:?}, the one for {part:?} was: {right}, and the seat aims at {chosen:?}"
            ));
        }
        let flown = fired(&mut fight, ship, |_, _| Ok(()))?;
        fight.wait(0.1);
        let whole = part_of(&mut fight, ship, "jammer")?.0;
        left.push(whole);
        said.push(format!(
            "aimed at {part:?} it did {} points of damage and left {} of 1000 of the jammer, and then the seat aims at {:?}",
            flown.damage,
            whole,
            seat(&mut fight)?.part
        ));
        if flown.damage == 0 || seat(&mut fight)?.part.is_some() {
            return Err(said.join(". "));
        }
    }
    // The engineer of the frigate starts to repair the part at once.
    check(left[0] == 1_000 && left[1] < 20, said.join(". "))
}

/// A courier without sensors.
const BLIND: &str = r#"
schema = 1

[[records]]
record = "kjk.vehicles:vehicle/courier"
[records.fields]
sensors_m = 0.0
"#;

/// The player orders the seat to aim at the part in `hardpoint`. The answer is whether the order
/// was taken.
fn takes_aim(fight: &mut Fight, hardpoint: &str) -> bool {
    fight.drive.notices();
    let hardpoint = Some(InternId::of(hardpoint));
    let order = Action::OrderCraft(CraftOrder::Aim { hardpoint });
    fight.drive.step(Command::default(), Some(order));
    !fight.drive.notices().contains(&Notice::CannotUse)
}

/// How whole the jammer of a frigate that flies past is after the player fired at it for three
/// seconds. The player has only guns and chose the jammer. With `leads` the ship always points to
/// where the help for aiming is, and otherwise straight at the jammer. The frigate
/// keeps its speed, although nobody flies it.
fn guns_at_the_jammer(leads: bool) -> Result<u16, String> {
    const SPEED: [f32; 3] = [0.0, 40.0, 0.0];
    let mut fight = Fight::new()?;
    let ship = fight.target(FRIGATE, [600.0, -60.0, -100.0], 90.0, SPEED)?;
    fight.wait(1.0);
    let own = fight.drive.craft;
    if !takes_aim(&mut fight, "jammer") {
        return Err(format!(
            "the order was refused, and the seat is {:?}",
            seat(&mut fight)?
        ));
    }
    let catalog = fight.drive.level.vehicles().clone();
    let courier = (catalog.vehicle(InternId::of(COURIER))).ok_or("no courier")?;
    let frigate = (catalog.vehicle(InternId::of(FRIGATE))).ok_or("no frigate")?;
    let rules = sim::part_rules(&rules::DEFAULTS);
    for _ in 0..3 * TICKS_A_SECOND {
        let chosen = seat(&mut fight)?;
        let state = (fight.drive.universe.craft(own)).ok_or("no ship")?;
        let there = fight
            .drive
            .universe
            .craft(ship)
            .and_then(|craft| craft.body);
        let Some((there, part)) = there.zip(chosen.part) else {
            break;
        };
        let (body, systems) = (state.body.zip(state.systems)).ok_or("no body")?;
        let supply = catalog.supply(&systems, &rules);
        let gun = catalog.seat_gun(courier, (&systems, &supply), (0, chosen.aim));
        let gun = gun.ok_or("the seat has no gun")?;
        let target = frigate.aimed_at(&there.body, Some(part));
        let from = CraftPos::from_metres(body.body.point(gun.at)).ok_or("too far away")?;
        let (to, away) = (
            target.pos.minus(from),
            sim_core::math::sub(target.vel, body.body.vel),
        );
        let way = match leads {
            true => vehicle_api::lead(to, away, gun.shot).ok_or("out of range")?,
            false => to,
        };
        let cell = (fight.drive.universe.cell_mut(CELL)).ok_or("no cell")?;
        cell.sim_mut().change_craft(ship, |craft| {
            if let Some(craft) = &mut craft.body {
                craft.body.vel = SPEED;
            }
        });
        cell.sim_mut().change_craft(own, |craft| {
            if let Some(craft) = &mut craft.body {
                craft.body.rot = vehicle_api::along(way);
                craft.body.spin = [0.0; 3];
            }
        });
        fight.drive.step(crate::guns::firing(), None);
    }
    Ok(part_of(&mut fight, ship, "jammer")?.0)
}

/// A pilot without a launcher, a gunner and a pilot without sensors can choose a part of the
/// target. Guns that point to the help for aiming hit the part, also when the target moves.
fn guns_aim_at_a_part() -> Result<String, String> {
    let mut chosen = Vec::new();
    for (who, mut fight) in [
        ("a gunner", aboard(TOP, 0.0)?),
        (
            "a pilot without sensors",
            Fight::among_vehicles(crate::with_a_mod("probe.blind", BLIND)?)?,
        ),
    ] {
        let nth = if who == "a gunner" {
            usize::from(TOP)
        } else {
            0
        };
        // Both see the ship in front of them.
        fight.target(FRIGATE, [600.0, 0.0, 0.0], 90.0, [0.0; 3])?;
        fight.wait(1.0);
        let taken = takes_aim(&mut fight, "jammer");
        let seats = fight.drive.state()?.seats.ok_or("no seats")?;
        let part = seats.0.get(nth).and_then(|seat| seat.part);
        if !taken || part != Some(InternId::of("jammer")) {
            return Err(format!(
                "the order of {who} was taken: {taken}, and the seats are {seats:?}"
            ));
        }
        chosen.push(who);
    }
    let [straight, led] = [guns_at_the_jammer(false)?, guns_at_the_jammer(true)?];
    check(
        // The engineer of the frigate starts to repair the part at once.
        led < 20 && straight == 1_000,
        format!(
            "{} chose the jammer of a frigate. Shots to the help for aiming left {led} of 1000 of the jammer of a frigate that flies past, and shots straight at it {straight}",
            chosen.join(" and ")
        ),
    )
}

/// While a jammer works, the enemies in its reach lose their locks and get no new ones.
fn jams_locks() -> Result<String, String> {
    let mut fight = fight(Some(JAMMING))?;
    let own = fight.drive.craft;
    let catalog = fight.drive.level.vehicles().clone();
    let reach = (catalog.part(InternId::of(JAMMER)))
        .and_then(|part| part.active?.jam_m)
        .map(f32::from)
        .ok_or("the jammer has no reach")?;
    let middle = fight.middle()?;
    // They look at the player's ship, do not move and do not fire.
    let mut hunters = Vec::new();
    for (far, up) in [(reach - 500.0, 0.0), (reach + 500.0, 200.0)] {
        let at = [middle[0] + far, middle[1], middle[2] + up];
        let still = (180.0, [0.0; 3]);
        hunters.push(put_as(&mut fight.drive, COURIER, at, still, |craft| {
            let pilot = CraftPilot::new(InternId::of(REGULAR), factions::HOSTILE_1);
            craft.pilot = Some(pilot);
            for part in craft.systems.iter_mut().flat_map(|own| &mut own.parts) {
                let gun = catalog.gun(part.part);
                part.on &= gun.is_some_and(|gun| gun.shot.record.guidance.is_some())
                    || part.hardpoint == InternId::of("reactor");
                part.wait_ms = u16::MAX;
            }
        })?);
    }
    let locks = |fight: &mut Fight| -> Vec<bool> {
        let mut has_lock = |craft: &SimId| {
            let seats = fight.drive.universe.craft(*craft)?.seats?;
            Some(seats.0.first()?.lock == Some(own))
        };
        (hunters.iter())
            .map(|craft| has_lock(craft).unwrap_or(false))
            .collect()
    };
    fight.wait(3.0);
    let before = locks(&mut fight);
    let press = holding(Command::default(), vehicle_buttons::COUNTERMEASURES);
    fight.drive.step(press, None);
    fight.wait(2.0);
    let during = locks(&mut fight);
    fight.wait(6.0);
    let after = locks(&mut fight);
    check(
        before == [true; 2] && during == [false, true] && after == [true; 2],
        format!(
            "of two enemies, one inside and one outside of the {reach:.0} m of the jammer, these had a lock: {before:?} before, {during:?} during and {after:?} after the jammer worked"
        ),
    )
}

/// A jammer leads missiles astray that follow a ship of its own side, and no others. The share is
/// that of the record.
fn jams_missiles() -> Result<String, String> {
    const EACH: usize = 60;
    let mut fight = fight(Some(JAMMING))?;
    let own = fight.drive.craft;
    let middle = fight.middle()?;
    let start_ms = fight.drive.snapshot()?.time_ms;
    let mut others = Vec::new();
    for (side, is_friend) in [(500.0, true), (-500.0, false)] {
        let at = [middle[0], middle[1] + side, middle[2]];
        others.push(put_as(
            &mut fight.drive,
            COURIER,
            at,
            (0.0, [0.0; 3]),
            |craft| {
                let faction = [factions::HOSTILE_1, factions::PLAYER][usize::from(is_friend)];
                let pilot = CraftPilot::new(InternId::of(REGULAR), faction);
                craft.pilot = Some(CraftPilot {
                    party: is_friend,
                    ..pilot
                });
            },
        )?);
    }
    let kind = InternId::of(MISSILE);
    for (target, side) in others.iter().zip([500.0, -500.0]) {
        for nth in 0..EACH {
            let aside = side + 6.0 * (nth as f32 - EACH as f32 / 2.0);
            let at = [middle[0] - 3_000.0, middle[1] + aside, middle[2]];
            let at = CraftPos::from_metres(at.map(f64::from)).ok_or("too far away")?;
            let body = RigidState {
                vel: [300.0, 0.0, 0.0],
                ..RigidState::at(at, vehicle_api::turned([0.0; 3]))
            };
            let state = CraftState {
                body: Some(CraftBody::new(kind, InternId::NONE, body)),
                missile: Some(CraftMissile {
                    shooter: own,
                    gun: 0,
                    gunner: None,
                    target: Some(*target),
                    part: None,
                    start_ms,
                }),
                ..CraftState::default()
            };
            (fight.drive.universe.spawn_craft_in_cell(CELL, &state))
                .ok_or("no number for a missile")?;
        }
    }
    let follow = |fight: &mut Fight| -> Result<Vec<usize>, String> {
        let snapshot = fight.drive.snapshot()?;
        let all = missiles(&snapshot);
        let count = |craft: &SimId| {
            let targets = all.iter().filter(|(_, own, _)| own.target == Some(*craft));
            targets.count()
        };
        Ok(others.iter().map(count).collect())
    };
    fight.drive.step(Command::default(), None);
    let before = follow(&mut fight)?;
    let press = holding(Command::default(), vehicle_buttons::COUNTERMEASURES);
    fight.drive.step(press, None);
    let after = follow(&mut fight)?;
    // The dice of 60 missiles with a chance of 40% are between these with a very high
    // probability.
    check(
        before == [EACH; 2] && (22..=50).contains(&after[0]) && after[1] == EACH,
        format!(
            "{before:?} missiles followed a ship of the own side and an enemy, and {after:?} still did after the jammer started"
        ),
    )
}

/// The captain of a frigate starts the jammer when a missile comes near.
fn captain_jams() -> Result<String, String> {
    let mut fight = fight(None)?;
    let ship = {
        let middle = fight.middle()?;
        let at = [middle[0] + 2_000.0, middle[1], middle[2]];
        put_as(&mut fight.drive, FRIGATE, at, (90.0, [0.0; 3]), |craft| {
            let pilot = CraftPilot::new(InternId::of(CAPTAIN), factions::HOSTILE_1);
            craft.pilot = Some(pilot);
            // Its guns would end the check early.
            for part in craft.systems.iter_mut().flat_map(|own| &mut own.parts) {
                part.wait_ms = match part.part == InternId::of(JAMMER) {
                    true => 0,
                    false => u16::MAX,
                };
            }
        })?
    };
    locked(&mut fight, 5.0)?.ok_or("there is no lock on the frigate")?;
    let before = part_of(&mut fight, ship, "jammer")?.1;
    fight.drive.step(launching(), None);
    let mut nearest = f32::MAX;
    let mut started = None;
    for _ in 0..8 * TICKS_A_SECOND {
        fight.drive.step(Command::default(), None);
        let snapshot = fight.drive.snapshot()?;
        let place = |id: SimId| {
            let craft = snapshot.crafts.iter().find(|(own, _)| *own == id)?;
            Some(craft.1.body?.body.pos)
        };
        if let Some((id, ..)) = missiles(&snapshot).first()
            && let (Some(missile), Some(frigate)) = (place(*id), place(ship))
        {
            nearest = nearest.min(length(missile.minus(frigate)));
        }
        if part_of(&mut fight, ship, "jammer")?.1 > 0 {
            started = Some(nearest);
            break;
        }
    }
    check(
        before == 0 && started.is_some_and(|far| (100.0..=1_000.0).contains(&far)),
        format!("the jammer started when the missile was {started:?} m away"),
    )
}

/// Records of missiles that make no sense are refused with the field in the message.
fn refuses() -> Result<String, String> {
    let mut said = Vec::new();
    for (record, field, value) in [
        (
            "shot/concussion_missile",
            "guidance",
            "\"kjk.vehicles:guidance/none\"",
        ),
        ("guidance/seeker", "turn_deg_s", "0.0"),
        ("guidance/seeker", "seeker_deg", "200.0"),
        ("guidance/seeker", "pursuit", "\"magic\""),
        ("guidance/seeker", "jammed_thousandths", "1001"),
        ("part/jammer", "active.reach_m", "0"),
        ("vehicle/courier", "sensors_m", "-5.0"),
    ] {
        let text = format!(
            "schema = 1\n[[records]]\nrecord = \"kjk.vehicles:{record}\"\n[records.fields]\n{field} = {value}\n"
        );
        match fight(Some(&text)) {
            Ok(_) => return Err(format!("{field} = {value} was not refused")),
            Err(error) if error.contains(field) => said.push(field),
            Err(error) => return Err(format!("the message about {field} is: {error}")),
        }
    }
    Ok(format!("refused: {}", said.join(", ")))
}

/// The probe group `missiles`.
pub fn probes() -> Checks {
    vec![
        ("a launcher locks on what is in front of it", locks()),
        (
            "a target of the guns is no lock for a missile",
            guns_lock_no_missile(),
        ),
        ("a key picks the next target", picks_the_next()),
        (
            "a key picks the target at the crosshair",
            picks_the_aimed_one(),
        ),
        ("a missile follows a ship that crosses its way", follows()),
        ("a missile loses a ship behind it", loses_its_target()),
        (
            "a late player locks on what the player sees",
            locks_the_past(),
        ),
        ("an enemy pilot fires missiles", pilots_fire()),
        ("a full cell takes no more missiles", waits_for_room()),
        (
            "a loaded game and a client have the same missiles",
            goes_on(),
        ),
        ("a missile whose target leaves space", target_leaves()),
        (
            "a move of the origin changes no hit of a missile",
            origin_moves(),
        ),
        (
            "a move of the origin changes nothing in a whole fight",
            origin_moves_in_a_fight(),
        ),
        (
            "a missile flies to the part that the player chose",
            aims_at_a_part(),
        ),
        (
            "guns are aimed at the part that the player chose",
            guns_aim_at_a_part(),
        ),
        (
            "a jammer ends the locks of the enemies in reach",
            jams_locks(),
        ),
        (
            "a jammer leads missiles astray that follow its side",
            jams_missiles(),
        ),
        ("a captain starts the jammer", captain_jams()),
        ("wrong records are refused", refuses()),
    ]
}
