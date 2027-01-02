//! Checks of what a hit does to a vehicle: its shields, its armour, its hull and
//! its parts.

use collision::UNIT;
use record::{ContentRecords, parse_record_toml};
use sim::combat::{Missile, Weapon};
use sim::probe::{Checks, check};
use sim::{Command, StepReason, TickInput, Universe, UniverseHead, UniverseLoadPolicy};
use sim_core::{InternId, SimId};
use sim_world::craft::CraftSystems;

use crate::guns::{Fight, WHOLE, firing, put_as};
use crate::{COURIER, Drive, PLAYER, TICK_MS, TICKS_A_SECOND, checked};

/// How far the other ship is from the player's ship, in metres.
const AWAY_M: f32 = 200.0;

const LASER: &str = "kjk.vehicles:part/light_laser_cannon";
const SHIELD: &str = "kjk.vehicles:part/light_shield";

/// The sides of a vehicle in the order of their shields, and how a ship has to be
/// turned so that the player shoots at this side.
const SIDES: [(&str, f32); 4] = [
    ("front", 180.0),
    ("rear", 0.0),
    ("left", 90.0),
    ("right", -90.0),
];

/// The courier with ion cannons.
const ION: &str = r#"
schema = 1

[[records]]
record = "kjk.vehicles:vehicle/courier"
[records.fields.loadout]
gun_left = "kjk.vehicles:part/light_ion_cannon"
gun_right = "kjk.vehicles:part/light_ion_cannon"
"#;

/// A warship with four shields. It is out of action when its bridge and its
/// reactor are destroyed. The damage of a laser cannot hurt its armour, and that
/// of the ion cannon can.
const WARSHIP: &str = r#"
schema = 1

[[records]]
record = "probe.war:part/core"
[records.fields]
name = "Core"
kind = "core"
points = 100

[[records]]
record = "probe.war:vehicle/warship"
[records.fields]
name = "Warship"
mass_kg = 9000000
hull = [{ at = [0.0, 0.0, 0.0], half = [80.0, 20.0, 20.0] }]
hull_points = 100
armour = "capital"
shield_sides = "quadrants"
disabled_by = "parts"
[records.fields.hardpoints.bridge]
order = 0
kinds = ["core"]
at = [78.0, 0.0, 0.0]
half = [4.0, 6.0, 6.0]
required = true
[records.fields.hardpoints.reactor]
order = 1
kinds = ["core"]
at = [-78.0, 0.0, 0.0]
half = [4.0, 6.0, 6.0]
required = true
[records.fields.hardpoints.shield]
order = 2
kinds = ["shield"]
[records.fields.loadout]
bridge = "probe.war:part/core"
reactor = "probe.war:part/core"
shield = "kjk.vehicles:part/light_shield"

[[records]]
record = "kjk.vehicles:damage_type/energy"
[records.fields.armour_thousandths]
capital = 0
"#;

/// A courier of the player among the records of `mods`.
fn fight(mods: &[&str]) -> Result<Fight, String> {
    let mut own = Vec::new();
    for (nth, text) in mods.iter().enumerate() {
        let name = format!("probe.shield{nth}");
        own.push((name, parse_record_toml(text, "probe.rec.toml")?));
    }
    let records: ContentRecords = vehicle_builtin::records()?.with(&own)?;
    let void = collision::BoxWorld::new();
    Fight::with(Drive::on_foot(void, checked(&records)?, true)?, WHOLE)
}

/// Puts a ship with its shields in front of the player's guns, turned by `yaw`.
fn shielded(fight: &mut Fight, vehicle: &str, yaw: f32) -> Result<SimId, String> {
    let middle = fight.middle()?;
    let at = [middle[0] + AWAY_M, middle[1], middle[2]];
    put_as(&mut fight.drive, vehicle, at, (yaw, [0.0; 3]), |_| {})
}

/// Fires until `count` shots are on their way, and waits until all are gone.
/// Returns how many there were. The two guns fire together.
fn volley(fight: &mut Fight, count: usize) -> Result<usize, String> {
    let mut fired = 0;
    while fired < count {
        fight.drive.step(firing(), None);
        let snapshot = fight.drive.snapshot()?;
        fired += (snapshot.shots.iter())
            .filter(|shot| shot.start_ms == snapshot.time_ms)
            .count();
    }
    // The shots need less than half a second to the other ship.
    while !fight.shots()?.is_empty() {
        fight.drive.step(Command::default(), None);
    }
    Ok(fired)
}

fn damage_of(fight: &Fight, gun: &str) -> Result<i32, String> {
    let gun = (fight.drive.catalog().gun(InternId::of(gun))).ok_or("there is no such gun")?;
    Ok(i32::from(gun.shot.record.damage))
}

/// The points of a whole shield, how many it gets back in a second and how long it
/// waits before that.
fn generator(fight: &Fight) -> Result<(i32, u32, u32), String> {
    let part = (fight.drive.catalog().part(InternId::of(SHIELD))).ok_or("no generator")?;
    let shield = part.record.shield.as_ref().ok_or("no shield")?;
    let wait_ms = u32::from(shield.recharge_after_ms);
    Ok((shield.points, shield.recharge_per_s, wait_ms))
}

/// The shield of the side that faces the guns takes the damage. The hull gets what
/// the shield cannot take, and the shield of the other side stays whole.
fn faces() -> Result<String, String> {
    let mut said = Vec::new();
    for (side, (name, yaw)) in SIDES[..2].iter().enumerate() {
        let mut fight = fight(&[])?;
        let damage = damage_of(&fight, LASER)?;
        let whole = generator(&fight)?.0;
        let ship = shielded(&mut fight, COURIER, *yaw)?;
        let hull = fight.hull(ship)?;
        // One shot fewer than the shield can take, and then a few more.
        let first = volley(&mut fight, (whole / damage) as usize - 2)? as i32;
        let half = fight.systems(ship)?;
        let more = volley(&mut fight, 6)? as i32;
        let after = fight.systems(ship)?;
        let through = (first + more) * damage - whole;
        let other = 1 - side;
        let is_right = half.shields[side] == whole - first * damage
            && half.hull == hull
            && after.shields[side] == 0
            && after.hull == hull - through
            && after.shields[other] == whole;
        if !is_right || through <= 0 {
            return Err(format!(
                "the {name} shield had {} points after {first} shots and {} after {more} more, the hull {} and {} of {hull}, and the other shield {} of {whole}",
                half.shields[side],
                after.shields[side],
                half.hull,
                after.hull,
                after.shields[other]
            ));
        }
        said.push(format!(
            "{first} shots took {} of {whole} points from the {name} shield, and {more} more went {through} points deep into the hull",
            first * damage
        ));
    }
    Ok(said.join(". "))
}

/// A shield waits after a hit and then charges by the number of its record. The
/// length of a tick changes nothing.
fn charges() -> Result<String, String> {
    let mut found = Vec::new();
    let (mut whole, mut wanted) = (0, 0);
    for msec in [8_u32, 12, 16, 48] {
        let mut fight = fight(&[])?;
        let (most, per_s, wait_ms) = generator(&fight)?;
        let ship = shielded(&mut fight, COURIER, 180.0)?;
        volley(&mut fight, 8)?;
        let systems = fight.systems(ship)?;
        let (low, left_ms) = (systems.shields[0], u32::from(systems.shield_wait_ms[0]));
        let mut run = |ms: u32| -> Result<i32, String> {
            for _ in 0..ms / msec {
                fight.drive.tick += 1;
                let tick = fight.drive.tick;
                let input = TickInput::default();
                (fight.drive.universe).step(tick, &input, msec, StepReason::Authority);
            }
            Ok(fight.systems(ship)?.shields[0])
        };
        // 48 ms is the longest of the ticks, and all others fit into it.
        let waits = (left_ms / 48) * 48;
        let still = run(waits)?;
        let charging = run(48 * 100)?;
        let full = run(48 * 400)?;
        if still != low || full != most || left_ms > wait_ms {
            return Err(format!(
                "with ticks of {msec} ms it had {low} points, {still} after waiting and {full} in the end"
            ));
        }
        (whole, wanted) = (most, ((waits + 4_800 - left_ms) * per_s / 1_000) as i32);
        found.push(charging - low);
    }
    check(
        found.iter().all(|got| (got - wanted).abs() <= 1),
        format!(
            "{found:?} points back in 4.8 s with ticks of 8, 12, 16 and 48 ms, and {wanted} are right. In the end it had all {whole} again"
        ),
    )
}

/// Ion damage takes twice as much from a shield, little from the hull and twice as
/// much from a part. What a shield cannot take goes through once and not twice.
fn ion() -> Result<String, String> {
    const SHOTS: usize = 10;
    let mut fight = fight(&[ION])?;
    let damage = damage_of(&fight, "kjk.vehicles:part/light_ion_cannon")?;
    let whole = generator(&fight)?.0;
    let ship = shielded(&mut fight, COURIER, 180.0)?;
    let new = fight.systems(ship)?;
    // The shield takes 40 points for each shot of 20. It has 300, so half of the
    // eighth shot goes through.
    let fired = volley(&mut fight, SHOTS)? as i32;
    let after = fight.systems(ship)?;
    let fits = whole / (2 * damage);
    let split = damage - (whole - fits * 2 * damage) / 2;
    let hull = split * 150 / 1_000 + (fired - fits - 1) * (damage * 150 / 1_000);
    let lost = new.hull - after.hull;
    let guns = |systems: &CraftSystems| -> i32 {
        (systems.parts.iter().take(2))
            .map(|part| i32::from(part.integrity))
            .sum()
    };
    let worn = guns(&new) - guns(&after);
    // A gun of the other ship has 150 points.
    let share = |points: i32| points * 2 * 1_000 / 150;
    let part = share(split) + (fired - fits - 1) * share(damage);
    check(
        after.shields[0] == 0 && lost == hull && worn == part,
        format!(
            "{fired} shots of {damage} points emptied a shield of {whole}, took {lost} points from the hull ({hull} are right) and {worn} thousandths from the guns ({part} are right)"
        ),
    )
}

/// Damage that cannot hurt an armour class takes the shield down and no more.
fn armour() -> Result<String, String> {
    let mut fight = fight(&[WARSHIP])?;
    let ship = shielded(&mut fight, "probe.war:vehicle/warship", 90.0)?;
    let new = fight.systems(ship)?;
    let fired = volley(&mut fight, 40)?;
    let after = fight.systems(ship)?;
    let parts = after.parts.iter().all(|part| part.integrity == 1_000);
    check(
        after.shields[2] == 0 && after.hull == new.hull && parts,
        format!(
            "after {fired} shots of a laser the shield has {} points and the hull {} of {}",
            after.shields[2], after.hull, new.hull
        ),
    )
}

/// Each of the four shields of a warship covers its own side. The ship works
/// without any hull points until its bridge and its reactor are destroyed.
fn warship() -> Result<String, String> {
    let name = "probe.war:vehicle/warship";
    for (side, (what, yaw)) in SIDES.iter().enumerate() {
        let mut fight = fight(&[WARSHIP])?;
        let ship = shielded(&mut fight, name, *yaw)?;
        let whole = generator(&fight)?.0;
        volley(&mut fight, 4)?;
        let shields = fight.systems(ship)?.shields;
        let hit: Vec<usize> = (0..4).filter(|side| shields[*side] < whole).collect();
        if hit != [side] {
            return Err(format!(
                "shots at the {what} left the shields with {shields:?} points"
            ));
        }
    }
    // First at the bow, and then at the stern of a ship with the same damage.
    let mut systems: Option<CraftSystems> = None;
    let (mut found, mut said) = (Vec::new(), Vec::new());
    for yaw in [180.0, 0.0] {
        let mut fight = fight(&[WARSHIP, ION])?;
        let middle = fight.middle()?;
        let at = [middle[0] + AWAY_M, middle[1], middle[2]];
        let ship = put_as(&mut fight.drive, name, at, (yaw, [0.0; 3]), |craft| {
            craft.systems = systems.take().or(craft.systems.take());
        })?;
        volley(&mut fight, 60)?;
        let now = fight.systems(ship)?;
        let vehicle = fight.drive.catalog().vehicle(InternId::of(name));
        let is_out = vehicle.is_some_and(|vehicle| vehicle.is_disabled(Some(&now)));
        found.push((now.hull, is_out));
        said.push(format!(
            "with {} hull points and parts at {} and {} thousandths it is {} action",
            now.hull,
            now.parts[0].integrity,
            now.parts[1].integrity,
            if is_out { "out of" } else { "in" }
        ));
        systems = Some(now);
    }
    check(
        found == [(0, false), (0, true)],
        format!(
            "each side has its own shield. The ship: {}",
            said.join(", then ")
        ),
    )
}

/// A worn generator charges more slowly, and a broken one makes no shield.
fn generators() -> Result<String, String> {
    const RUN_S: f32 = 4.0;
    let mut back = Vec::new();
    for integrity in [1_000_u16, 500, 250, 0] {
        let mut fight = fight(&[])?;
        let middle = fight.middle()?;
        let at = [middle[0], middle[1] + 60.0, middle[2]];
        let shield = InternId::of(SHIELD);
        let ship = put_as(&mut fight.drive, COURIER, at, (0.0, [0.0; 3]), |craft| {
            let Some(systems) = &mut craft.systems else {
                return;
            };
            systems.shields = [100, 100, 0, 0];
            for part in systems.parts.iter_mut().filter(|part| part.part == shield) {
                part.integrity = integrity;
            }
        })?;
        fight.wait(RUN_S);
        back.push(fight.systems(ship)?.shields);
    }
    let per_s = {
        let fight = fight(&[])?;
        generator(&fight)?.1 as i32
    };
    let full = per_s * RUN_S as i32;
    let near = |points: i32, wanted: i32| (points - 100 - wanted).abs() <= 2;
    check(
        near(back[0][0], full)
            && near(back[1][0], full)
            && near(back[2][0], full / 2)
            && back[3] == [0; 4]
            && back.iter().all(|shields| shields[0] == shields[1]),
        format!(
            "a shield with 100 points has {}, {}, {} and {} after 4 s with a generator at 100%, 50%, 25% and 0%",
            back[0][0], back[1][0], back[2][0], back[3][0]
        ),
    )
}

/// A saved game goes on with the same shields.
fn goes_on() -> Result<String, String> {
    let mut fight = fight(&[])?;
    let ship = shielded(&mut fight, COURIER, 180.0)?;
    volley(&mut fight, 6)?;
    let head = fight.drive.universe.to_head().encode();
    let level = fight.drive.level.clone();
    let head = UniverseHead::decode(&head).map_err(|error| error.to_string())?;
    let mut saved = Universe::from_head(&head, |_| level.clone(), UniverseLoadPolicy::default())
        .map(|loaded| loaded.universe)
        .map_err(|error| error.to_string())?;
    let mut input = TickInput::default();
    input.insert(PLAYER, firing());
    for nth in 0..6 * TICKS_A_SECOND {
        // Some more shots, and then the shield charges.
        let command = if nth < 50 {
            firing()
        } else {
            Command::default()
        };
        input.insert(PLAYER, command);
        let own = fight.drive.step(command, None);
        let tick = fight.drive.tick;
        let step = saved.step(tick, &input, TICK_MS, StepReason::Authority);
        if step.universe_hash() != own.universe_hash() {
            return Err(format!("the loaded game differs in tick {tick}"));
        }
    }
    let shields = fight.systems(ship)?.shields;
    Ok(format!(
        "the same for 6 s, with {shields:?} points in the end"
    ))
}

/// Records that make no sense are refused, and the message names the field.
fn refused() -> Result<String, String> {
    let cases = [
        (
            r#"
schema = 1
[[records]]
record = "probe.bad:part/dome"
[records.fields]
name = "Dome"
kind = "utility"
shield = { points = 100, recharge_per_s = 5 }
"#,
            "kind",
        ),
        (
            r#"
schema = 1
[[records]]
record = "probe.bad:vehicle/hulk"
[records.fields]
name = "Hulk"
mass_kg = 100
hull_points = 10
disabled_by = "parts"
"#,
            "disabled_by",
        ),
        (
            r#"
schema = 1
[[records]]
record = "kjk.vehicles:vehicle/courier"
[records.fields]
armour = "thick"
"#,
            "armour",
        ),
    ];
    for (text, field) in cases {
        let own = parse_record_toml(text, "bad.rec.toml")?;
        let records = vehicle_builtin::records()?.with(&[("probe.bad".to_string(), own)])?;
        let Err(says) = checked(&records) else {
            return Err(format!("a wrong `{field}` was not refused"));
        };
        if !says.contains(field) {
            return Err(format!("the message about `{field}` is: {says}"));
        }
    }
    Ok("a shield on a part of another kind, a ship without the parts that it needs, and an unknown armour".into())
}

/// A blaster bolt of a character takes points from the hull of a light vehicle, and none from
/// a warship. The bolt is gone after that. `vehicle` stands 150 m in front of the player.
fn shot_at(vehicle: &str, space: bool) -> Result<(i32, bool), String> {
    let catalog = checked(&vehicle_builtin::records()?)?;
    let mut drive = Drive::with(
        vehicle,
        [150.0, 0.0, 1.0],
        space,
        (crate::ground(), catalog),
    )?;
    let from = crate::soles(&drive.character()?);
    let hull = |drive: &mut Drive| -> Result<i32, String> {
        Ok(drive.state()?.systems.ok_or("no systems")?.hull)
    };
    let before = hull(&mut drive)?;
    let owner = drive.player;
    let bolt = Missile {
        owner,
        weapon: Weapon::UNARMED,
        cadence_ms: 500,
        share: 1_000,
        base: [from[0] + 1.0, from[1], from[2] + 1.0].map(|part| part / UNIT),
        from_ms: drive.snapshot()?.time_ms,
        velocity: [60.0 / UNIT, 0.0, 0.0],
        half_size: 1.0,
        blockable: true,
        until_ms: drive.snapshot()?.time_ms + 10_000,
        lob: None,
        held: None,
        scripted: false,
        power: false,
    };
    let bolt = (drive.universe.spawn_bolt_in_cell(crate::CELL, bolt)).ok_or("no bolt")?;
    drive.run(Command::default(), 3.5);
    let is_gone = !(drive.snapshot()?.entities.iter()).any(|entity| entity.id == bolt);
    Ok((before - hull(&mut drive)?, is_gone))
}

fn small_arms() -> Result<String, String> {
    let (bike, bike_gone) = shot_at(crate::BIKE, false)?;
    let (frigate, frigate_gone) = shot_at("kjk.vehicles:vehicle/frigate", true)?;
    check(
        bike == 6 && frigate == 0 && bike_gone && frigate_gone,
        format!("a bolt takes {bike} points from a bike and {frigate} from a frigate"),
    )
}

/// Every check, by name.
pub fn probes() -> Checks {
    vec![
        (
            "the shield of the side that is hit takes the damage",
            faces(),
        ),
        (
            "a shield waits and charges, with ticks of any length",
            charges(),
        ),
        ("ion damage is for shields and parts", ion()),
        ("damage that armour stops hurts only the shield", armour()),
        (
            "a warship has four shields and works until its parts break",
            warship(),
        ),
        ("a shield is as good as its generator", generators()),
        ("a blaster bolt hurts a bike and no warship", small_arms()),
        ("a loaded game has the same shields", goes_on()),
        ("wrong shields and armour are refused", refused()),
    ]
}
