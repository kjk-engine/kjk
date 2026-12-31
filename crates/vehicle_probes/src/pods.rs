//! Checks of escape pods, of wrecks that break up and of people who drift in space.

use std::sync::Arc;

use collision::BoxWorld;
use sim::action::Goal;
use sim::probe::{Checks, check};
use sim::visitors::MAX_VISITORS;
use sim::{
    Command, LevelCraft, Seat, TickInput, TravelStep, UniverseRecording, WorldConfig, buttons,
};
use sim_core::math::sub;
use sim_core::{CellId, InternId, SimId};
use sim_world::combat::sheet::factions;
use sim_world::craft::{Contact, CraftPilot, CraftState, vehicle_buttons};
use sim_world::notice::Notice;
use vehicle_api::{VehicleCatalog, VehicleDef};

use crate::docks::{ABOARD, GAP_M, INSIDE, STATION, Voyage, frame_of, level_at, void_with};
use crate::forced::{MATE, OWNER, RAIDER, Raid};
use crate::guns::{Fight, put_as};
use crate::landing::SITE;
use crate::repairs::{sit_down, with_gunner};
use crate::travel::{DANTOOINE, FIELD, GUEST, PILOT, Trip, id};
use crate::turrets::{FREIGHTER, aboard_of};
use crate::{
    CELL as SPACE, COURIER, Drive, TICK_MS, TICKS_A_SECOND, ahead, checked, holding, length,
    level_on, soles, vehicles,
};

pub(crate) const POD: &str = "kjk.vehicles:vehicle/escape_pod";
const ADRIFT: &str = "kjk.vehicles:object/person_adrift";

/// A mod with a small ship without pods that breaks up, and with a courier that does.
const WRECKS: &str = r#"
schema = 1

[[records]]
record = "probe.wreck:vehicle/skiff"
[records.fields]
name = "Skiff"
mass_kg = 5000
hull = [{ at = [0.0, 0.0, 0.0], half = [2.0, 1.0, 1.0] }]
hull_points = 200
tuning = { vacuum = "kjk.vehicles:handling/courier_space" }
breaks_up_ms = 3000
[records.fields.seats.pilot]
kind = "pilot"
at = [1.0, 0.0, 0.0]
channels = ["flight"]

[[records]]
record = "kjk.vehicles:vehicle/courier"
[records.fields]
breaks_up_ms = 3000
"#;

const SKIFF: &str = "probe.wreck:vehicle/skiff";

fn ejecting() -> Command {
    holding(Command::default(), vehicle_buttons::EJECT)
}

/// The craft that the player sits in.
fn ship_of(drive: &mut Drive) -> Option<SimId> {
    let player = drive.player();
    Some(drive.universe.craft(player)?.attached?.parent)
}

fn is_a(state: &CraftState, vehicle: &str) -> bool {
    (state.body).is_some_and(|body| body.class == InternId::of(vehicle))
}

/// How many pods the craft still has.
fn pods_of(drive: &mut Drive, craft: SimId) -> Result<usize, String> {
    let systems = drive.universe.craft(craft).and_then(|craft| craft.systems);
    let systems = systems.ok_or("the ship is gone")?;
    let whole = systems.parts.iter().filter(|part| part.integrity > 0);
    let catalog = drive.catalog();
    Ok(whole
        .filter(|part| {
            catalog
                .part(part.part)
                .is_some_and(|part| part.pod.is_some())
        })
        .count())
}

/// A pilot leaves a ship that an enemy attacks.
fn from_the_seat() -> Result<String, String> {
    let mut fight = Fight::new()?;
    let middle = fight.middle()?;
    let there = [middle[0] + 900.0, middle[1], middle[2]];
    let enemy = put_as(
        &mut fight.drive,
        COURIER,
        there,
        (180.0, [0.0; 3]),
        |craft| {
            let regular = InternId::of("kjk.vehicles:pilot/regular");
            craft.pilot = Some(CraftPilot::new(regular, factions::HOSTILE_1));
        },
    )?;
    let ship = fight.drive.craft;
    let whole = fight.hull(ship)?;
    fight.drive.run(ahead(1.0), 0.5);
    let mut waited = 0;
    while fight.hull(ship)? == whole && waited < 60 * TICKS_A_SECOND {
        fight.drive.step(ahead(0.3), None);
        waited += 1;
    }
    let lost = whole - fight.hull(ship)?;
    let before = fight.drive.body()?.body;
    let had = pods_of(&mut fight.drive, ship)?;
    fight.drive.step(ejecting(), None);
    let pod = ship_of(&mut fight.drive).ok_or("the player sits nowhere")?;
    let new = fight.drive.universe.craft(pod).ok_or("the pod is gone")?;
    let body = new.body.ok_or("the pod has no body")?.body;
    let speed = length(sub(body.vel, before.vel));
    let left = pods_of(&mut fight.drive, ship)?;
    // Holding the key does not ask again, and a pod has no pod of its own.
    fight.drive.run(ejecting(), 0.5);
    let quiet = fight.drive.notices().is_empty();
    fight.drive.step(Command::default(), None);
    fight.drive.step(ejecting(), None);
    let told = fight.drive.notices();
    let mut chased = false;
    let mut nearest = f32::MAX;
    let mut fastest = 0.0f32;
    for _ in 0..20 * TICKS_A_SECOND {
        fight.drive.step(ahead(1.0), None);
        let own = fight.drive.universe.craft(pod).ok_or("the pod is gone")?;
        let own = own.body.ok_or("the pod has no body")?.body;
        let foe = fight
            .drive
            .universe
            .craft(enemy)
            .ok_or("the enemy is gone")?;
        chased |= foe.pilot.is_some_and(|pilot| pilot.target == Some(pod));
        let foe = foe.body.ok_or("the enemy has no body")?.body;
        nearest = nearest.min(length(sub(foe.pos.metres_f32(), own.pos.metres_f32())));
        fastest = fastest.max(length(own.vel));
    }
    let hull = fight.hull(pod)?;
    check(
        is_a(&new, POD)
            && (had, left) == (2, 1)
            && (speed - 20.0).abs() < 1.0
            && quiet
            && told == [Notice::CannotUse]
            && !chased
            && hull == 150
            && lost > 0,
        format!(
            "the enemy had taken {lost} hull points when the pilot left. The pod flew off with {speed:.1} m/s on top of the speed of the ship, which had {had} pods before and {left} after. A second press said {told:?}. In 20 s the enemy came as close as {nearest:.0} m and did not attack the pod, which still has {hull} points: {}",
            !chased
        ),
    )
}

/// A crew leaves from the inside of a ship and from the pilot's seat.
fn from_inside() -> Result<String, String> {
    // Too far from any pod.
    let mut far = Raid::with_mate([-4.0, 0.0])?;
    far.press(&[(MATE, ejecting())]);
    let refused = far.told();
    let mut raid = Raid::with_mate([6.4, -1.7])?;
    raid.press(&[(MATE, ejecting())]);
    let on = |raid: &mut Raid, seat: sim::Seat| -> Result<Option<SimId>, String> {
        let who = raid.who[usize::from(seat.0)];
        Ok(raid
            .craft(who)
            .ok()
            .and_then(|state| Some(state.attached?.parent)))
    };
    let mate = on(&mut raid, MATE)?.ok_or("the player inside did not get away")?;
    let home = raid.drive.universe.seat_cell(MATE);
    raid.press(&[(OWNER, ejecting())]);
    let owner = on(&mut raid, OWNER)?.ok_or("the pilot is gone")?;
    let are_pods = is_a(&raid.craft(mate)?, POD) && is_a(&raid.craft(owner)?, POD);
    raid.run(TickInput::default(), 2.0);
    let ship = raid
        .craft(raid.ship)?
        .body
        .ok_or("no ship")?
        .body
        .pos
        .metres_f32();
    let mut far_from = Vec::new();
    for pod in [mate, owner] {
        let pod = raid.craft(pod)?.body.ok_or("no pod")?.body.pos.metres_f32();
        far_from.push(sub(pod, ship)[1]);
    }
    let left = pods_of(&mut raid.drive, raid.ship)?;
    check(
        refused == [(MATE, Notice::OutOfReach)]
            && home == Some(SPACE)
            && are_pods
            && mate != owner
            && left == 0
            && far_from[0] < -20.0
            && far_from[1] > 20.0,
        format!(
            "10 m from the pods the key said {refused:?}. The player inside and the pilot left in two pods, which were {:.0} m to the right and {:.0} m to the left of the ship after 2 s. The ship has {left} pods left",
            -far_from[0], far_from[1]
        ),
    )
}

/// Puts so many creatures into `cell` that nobody else can come into it.
pub(crate) fn fill(drive: &mut Drive, cell: CellId) -> Result<(), String> {
    const IN_A_ROW: usize = 64;
    // A little less than 4 m are between them.
    const APART: f32 = 150.0;
    for nth in 0..=MAX_VISITORS {
        let [x, y] = [nth % IN_A_ROW, nth / IN_A_ROW].map(|own| own as f32 * APART + 4_000.0);
        let new = (drive.universe).spawn_npc_in_cell(cell, "GUEST", "guest", [x, y, 0.0], 8, 5);
        if new.is_none() {
            return Ok(());
        }
    }
    Err("the cell never got full".to_string())
}

/// The cell in space has no room for one more character. A player inside of the ship stays there,
/// and the ship keeps its pods.
fn keeps_its_pod() -> Result<String, String> {
    let mut raid = Raid::with_mate([6.4, -1.7])?;
    let before = pods_of(&mut raid.drive, raid.ship)?;
    let inside = raid.drive.universe.seat_cell(MATE);
    fill(&mut raid.drive, SPACE)?;
    raid.press(&[(MATE, ejecting())]);
    let told = raid.told();
    let after = pods_of(&mut raid.drive, raid.ship)?;
    let stays = raid.drive.universe.seat_cell(MATE) == inside;
    check(
        before == 2 && after == before && stays && told == [(MATE, Notice::CannotUse)],
        format!(
            "the ship had {before} pods before and {after} after the key was pressed. The player stayed inside: {stays}. The player was told {told:?}"
        ),
    )
}

/// A pod docks at a station, and its passenger gets out there.
fn at_a_station() -> Result<String, String> {
    let mut drive = Drive::on_foot(BoxWorld::new(), vehicles()?, true)?;
    let [x, y, z] = soles(&drive.character()?);
    // The collar is 1.5 m away from the front port of the station.
    let place = [x + 0.2, y, z + 1.0];
    let hub = [place[0] - 38.0 - 1.4 - 1.5, y, z + 0.75];
    let station = put_as(&mut drive, STATION, hub, (0.0, [0.0; 3]), |_| {})?;
    let pod = put_as(&mut drive, POD, place, (180.0, [0.0; 3]), |_| {})?;
    drive.craft = pod;
    drive.enter(0);
    drive.seated(0)?;
    let catalog = Arc::clone(drive.level.vehicles());
    let inside = level_at(INSIDE, &drive.level, &catalog);
    let (frame, config) = (frame_of(INSIDE, station), WorldConfig::one_seat());
    (drive.universe).activate_cell(INSIDE, frame, inside, config)?;
    drive.step(holding(Command::default(), vehicle_buttons::DOCK), None);
    drive.run(Command::default(), 6.0);
    let docked = drive.body()?.contact;
    let leave = Command {
        buttons: buttons::USE,
        ..Command::default()
    };
    drive.step(leave, None);
    drive.step(Command::default(), None);
    let home = drive.universe.seat_cell(crate::PLAYER);
    let mut stayed = None;
    for tick in 0..15 * TICKS_A_SECOND {
        drive.step(Command::default(), None);
        if drive.universe.craft(pod).is_none() {
            stayed = Some(tick as f32 / TICKS_A_SECOND as f32);
            break;
        }
    }
    drive.run(Command::default(), 0.1);
    let still = drive.universe.seat_cell(crate::PLAYER);
    check(
        matches!(docked, Contact::Docked(by, 0) if by == station)
            && home == Some(INSIDE)
            && still == home
            && stayed.is_some_and(|seconds| (9.5..10.5).contains(&seconds)),
        format!(
            "the pod is {docked:?}, the passenger got out into {home:?}, and the empty pod broke up after {stayed:?} s"
        ),
    )
}

fn wreck(craft: &mut CraftState) {
    if let Some(systems) = &mut craft.systems {
        systems.hull = 0;
    }
}

/// Wrecks break up. Somebody aboard leaves in a pod, or drifts in space without one.
fn breaks_up() -> Result<String, String> {
    let made = || -> Result<Drive, String> {
        let own = record::parse_record_toml(WRECKS, "wrecks.rec.toml")
            .map_err(|error| format!("{error:?}"))?;
        let records = vehicle_builtin::records()?.with(&[("probe.wreck".to_string(), own)])?;
        Drive::on_foot(BoxWorld::new(), crate::checked(&records)?, true)
    };
    let gone_after = |drive: &mut Drive, craft: SimId, most: u64| {
        (0..most * TICKS_A_SECOND).find(|_| {
            drive.step(Command::default(), None);
            drive.universe.craft(craft).is_none()
        })
    };
    let seconds = |ticks: Option<u64>| ticks.map(|t| (t + 1) as f32 * TICK_MS as f32 / 1_000.0);
    let mut drive = made()?;
    let [x, y, z] = soles(&drive.character()?);
    let beside = [x, y + 60.0, z];
    let still = (0.0, [0.0; 3]);
    let empty = put_as(&mut drive, SKIFF, beside, still, wreck)?;
    let whole = put_as(&mut drive, SKIFF, [x, y - 60.0, z], still, |_| {})?;
    let empty = seconds(gone_after(&mut drive, empty, 6));
    let whole = seconds(gone_after(&mut drive, whole, 6));
    // Somebody sits in a wreck without a pod.
    let mut alone = made()?;
    alone.craft = put_as(&mut alone, SKIFF, [x - 1.0, y, z + 1.0], still, |_| {})?;
    alone.enter(0);
    alone.seated(0)?;
    let own = alone.craft;
    let cell = alone.universe.cell_mut(SPACE).ok_or("no cell")?;
    cell.sim_mut().change_craft(own, wreck);
    let lost = seconds(gone_after(&mut alone, own, 8));
    let object = ship_of(&mut alone).and_then(|object| alone.universe.craft(object));
    let is_adrift = object.is_some_and(|object| is_a(&object, ADRIFT));
    // The courier has two pods.
    let mut saved = made()?;
    saved.craft = put_as(
        &mut saved,
        COURIER,
        [x - 6.5, y - 0.6, z + 1.0],
        still,
        |_| {},
    )?;
    saved.enter(0);
    saved.seated(0)?;
    let own = saved.craft;
    let cell = saved.universe.cell_mut(SPACE).ok_or("no cell")?;
    cell.sim_mut().change_craft(own, wreck);
    let left = seconds(gone_after(&mut saved, own, 6));
    let pod = ship_of(&mut saved).and_then(|pod| saved.universe.craft(pod));
    let is_saved = pod.is_some_and(|pod| is_a(&pod, POD));
    let is_three = |after: Option<f32>| after.is_some_and(|after| (after - 3.0).abs() < 0.02);
    check(
        is_three(empty)
            && whole.is_none()
            && is_three(lost)
            && is_adrift
            && is_three(left)
            && is_saved,
        format!(
            "an empty wreck broke up after {empty:?} s and a whole empty ship after {whole:?}. A wreck without a pod broke up after {lost:?} s, and its pilot drifts in space: {is_adrift}. A wreck with pods broke up after {left:?} s, and its pilot was in a pod: {is_saved}"
        ),
    )
}

/// A pilot leaves a wreck without a pod, drifts in space, and another ship takes the pilot on
/// board as soon as it has a free seat.
fn drifts() -> Result<String, String> {
    let mut raid = Raid::with_mate([6.4, -1.7])?;
    let (ship, rescuer, who) = (raid.ship, raid.pod, raid.who[usize::from(OWNER.0)]);
    let parts = |raid: &mut Raid, hull: i32| {
        raid.change(ship, |craft| {
            if let Some(systems) = &mut craft.systems {
                systems.hull = hull;
                for part in &mut systems.parts {
                    part.integrity = 0;
                }
            }
        })
    };
    // Nobody jumps out of a ship that still works.
    parts(&mut raid, 100)?;
    raid.press(&[(OWNER, ejecting())]);
    let refused = raid.told();
    parts(&mut raid, 0)?;
    let before = raid.craft(ship)?.body.ok_or("no ship")?.body;
    raid.press(&[(OWNER, ejecting())]);
    let quiet = raid.told();
    let holds = |raid: &mut Raid| -> Result<SimId, String> {
        let on = raid.craft(who)?.attached.ok_or("the pilot sits nowhere")?;
        Ok(on.parent)
    };
    let object = holds(&mut raid)?;
    let new = raid.craft(object)?;
    let is_object = is_a(&new, ADRIFT) && new.object.is_some();
    let body = new.body.ok_or("the object has no body")?.body;
    let speed = length(sub(body.vel, before.vel));
    raid.reload()?;
    raid.run(TickInput::default(), 3.0);
    let later = raid.craft(object)?.body.ok_or("the object is gone")?.body;
    let far = length(sub(later.pos.metres_f32(), body.pos.metres_f32()));

    // The other ship has no free seat at first.
    let shut = |raid: &mut Raid, shut: bool| {
        raid.change(rescuer, |craft| {
            let seats = craft.seats.iter_mut().flat_map(|seats| &mut seats.0);
            seats.for_each(|seat| seat.shut = Some(shut));
        })
    };
    let rescues = holding(Command::default(), vehicle_buttons::USE_OBJECT);
    shut(&mut raid, true)?;
    raid.press(&[(RAIDER, rescues)]);
    let full = raid.told();
    let still = holds(&mut raid)?;
    shut(&mut raid, false)?;
    raid.press(&[(RAIDER, rescues)]);
    let told = raid.told();
    let home = holds(&mut raid)?;
    let seats = raid.craft(rescuer)?.seats.ok_or("the ship has no seats")?;
    let seat = seats.0.iter().position(|seat| seat.occupant == Some(who));
    let is_gone = raid.craft(object).is_err();
    check(
        refused == [(OWNER, Notice::CannotUse)]
            && quiet.is_empty()
            && is_object
            && (speed - 1.5).abs() < 0.05
            && (far - speed * 3.0).abs() < 0.5
            && full == [(RAIDER, Notice::CannotUse)]
            && still == object
            && told.is_empty()
            && home == rescuer
            && seat == Some(2)
            && is_gone,
        format!(
            "in a ship that works the key said {refused:?}. From the wreck the pilot drifted away with {speed:.2} m/s and was {far:.1} m farther away after 3 s. A ship without a free seat was told {full:?}. With free seats the pilot sat in the seat {seat:?} of it, and the object was gone: {is_gone}"
        ),
    )
}

/// A ship is in the level from the start and out of action, as the stage of the game has it that
/// shows how a ship breaks up. `stage` gives the changes of its record and its place there. The
/// player sits down in it and drifts in space afterwards.
pub fn on_a_stage(
    stage: impl Fn(&VehicleCatalog, &VehicleDef) -> (String, LevelCraft),
) -> Result<String, String> {
    let (mut done, mut wrong) = (Vec::new(), Vec::new());
    for name in [COURIER, FREIGHTER, "kjk.vehicles:vehicle/frigate"] {
        let whole = vehicles()?;
        let ship = whole.vehicle(InternId::of(name)).ok_or("no such ship")?;
        let (changes, start) = stage(&whole, ship);
        let changes = record::parse_record_toml(&changes, "stage.rec.toml")?;
        let records = vehicle_builtin::records()?.with(&[("probe.stage".to_string(), changes)])?;
        let catalog = checked(&records)?;
        let ship = catalog.vehicle(start.vehicle).ok_or("the ship is gone")?;
        let after_s = ship.record.breaks_up_ms.ok_or("the ship stays")? as f32 / 1_000.0;
        let here = LevelCraft {
            at: [0.0; 3],
            ..start
        };
        let level = level_on(BoxWorld::new(), catalog.clone())?.with_crafts(vec![here]);
        let mut drive = Drive::in_level(level, true)?;
        drive.step(Command::default(), None);
        let crafts = drive.snapshot()?.crafts;
        let (id, state) = crafts.first().ok_or("the level has no ship")?;
        let is_out = catalog
            .vehicle(start.vehicle)
            .is_some_and(|ship| ship.is_disabled(state.systems.as_ref()));
        drive.craft = *id;
        drive.enter(0);
        drive.seated(0)?;
        drive.run(Command::default(), after_s - 1.5);
        let stays = drive.state().is_ok();
        drive.run(Command::default(), 2.0);
        let is_gone = drive.state().is_err();
        let on = ship_of(&mut drive).and_then(|on| drive.universe.craft(on));
        let drifts = on.is_some_and(|on| is_a(&on, ADRIFT));
        let steps = [
            ("it starts as a wreck", start.is_wreck),
            ("it is out of action", is_out),
            ("it stays for a while", stays),
            ("it is gone afterwards", is_gone),
            ("its pilot drifts", drifts),
        ];
        let failed = steps.iter().filter(|(_, is_right)| !is_right);
        wrong.extend(failed.map(|(step, _)| format!("{name}: {step}")));
        done.push(name);
    }
    check(
        wrong.is_empty(),
        format!(
            "each ship breaks up at its time, and its pilot drifts in space: {done:?}. Not true: {wrong:?}"
        ),
    )
}

/// The pods in the cell, each with whether somebody sits in it.
fn pods_in(drive: &mut Drive) -> Result<Vec<(SimId, bool)>, String> {
    let crafts = drive.snapshot()?.crafts;
    let pods = crafts.into_iter().filter(|(_, state)| is_a(state, POD));
    Ok(pods
        .map(|(id, state)| {
            let mut seats = state.seats.into_iter().flat_map(|seats| seats.0);
            (id, seats.any(|seat| seat.occupant.is_some()))
        })
        .collect())
}

/// The pilot and the two gunners of an AI ship leave it one after the other when it is out of
/// action. Their pods wait a little way off, nobody attacks them, and later they are gone.
fn ai_crews_leave() -> Result<String, String> {
    let mut drive = Drive::on_foot(BoxWorld::new(), vehicles()?, true)?;
    let regular = InternId::of("kjk.vehicles:pilot/regular");
    let still = (0.0, [0.0; 3]);
    let ship = put_as(&mut drive, FREIGHTER, [500.0, 0.0, 0.0], still, |craft| {
        craft.pilot = Some(CraftPilot::new(regular, factions::HOSTILE_1));
        wreck(craft);
    })?;
    let whole = put_as(&mut drive, FREIGHTER, [500.0, 400.0, 0.0], still, |craft| {
        craft.pilot = Some(CraftPilot::new(regular, factions::HOSTILE_1));
    })?;
    // An enemy of the crew, who sees the pods.
    put_as(&mut drive, COURIER, [500.0, -900.0, 0.0], still, |craft| {
        craft.pilot = Some(CraftPilot {
            party: true,
            ..CraftPilot::new(regular, factions::PLAYER)
        });
    })?;
    let (mut left_at, mut far, mut hurt) = (Vec::new(), 0.0_f32, false);
    let mut before = 0;
    for tick in 0..40 * TICKS_A_SECOND {
        drive.step(Command::default(), None);
        if tick % 25 != 0 {
            continue;
        }
        let pods = pods_in(&mut drive)?;
        for _ in before..pods.len() {
            left_at.push(tick as f32 / TICKS_A_SECOND as f32);
        }
        before = pods.len();
        let wreck = drive.universe.craft(ship).and_then(|craft| craft.body);
        let wreck = wreck.ok_or("the wreck is gone")?.body.pos.metres_f32();
        for (pod, _) in pods {
            let craft = drive.universe.craft(pod).ok_or("a pod is gone")?;
            let at = craft.body.ok_or("no body")?.body.pos.metres_f32();
            far = far.max(length(sub(at, wreck)));
            hurt |= craft.systems.is_none_or(|systems| systems.hull < 150);
        }
    }
    let (pods, of_wreck) = (pods_in(&mut drive)?, pods_of(&mut drive, ship)?);
    let of_whole = pods_of(&mut drive, whole);
    drive.run(Command::default(), 40.0);
    let later = pods_in(&mut drive)?.len();
    let is_apart = left_at
        .windows(2)
        .all(|two| (1.3..1.7).contains(&(two[1] - two[0])));
    check(
        pods.len() == 3
            && pods.iter().all(|(_, is_taken)| !is_taken)
            && of_wreck == 1
            && of_whole.as_ref().is_ok_and(|left| *left == 4)
            && is_apart
            && (1_500.0..2_300.0).contains(&far)
            && !hurt
            && later == 0
            && drive.universe.craft(ship).is_some(),
        format!(
            "{} of the crew left after {left_at:?} s, and {of_wreck} pod stayed behind. The pods were {far:.0} m away at most, and hurt: {hurt}. After 80 s {later} of them were left. The other ship still has {of_whole:?} pods",
            pods.len()
        ),
    )
}

/// The crew stays with a player who is aboard a wreck, and leaves after the player did.
fn crews_wait_for_players() -> Result<String, String> {
    let mut fight = aboard_of(with_gunner()?, 0, 0.0)?;
    let gunner = sit_down(&mut fight, 2)?;
    let ship = fight.drive.craft;
    let cell = fight.drive.universe.cell_mut(SPACE).ok_or("no cell")?;
    cell.sim_mut().change_craft(ship, wreck);
    fight.drive.run(Command::default(), 6.0);
    let stayed = pods_in(&mut fight.drive)?.len();
    fight.drive.step(ejecting(), None);
    fight.drive.run(Command::default(), 6.0);
    let pods = pods_in(&mut fight.drive)?;
    let on = fight.drive.universe.craft(gunner);
    let on = on.and_then(|state| state.attached).map(|on| on.parent);
    let is_in_pod = pods.iter().any(|(pod, _)| Some(*pod) == on);
    let taken = pods.iter().filter(|(_, is_taken)| *is_taken).count();
    // Nobody picks up a character who has a body.
    fight.drive.run(Command::default(), 80.0);
    let later = pods_in(&mut fight.drive)?.len();
    check(
        stayed == 0 && pods.len() == 3 && taken == 2 && is_in_pod && later == 2,
        format!(
            "{stayed} pods left while the player was aboard. Then {} left, {taken} of them with a character who has a body, and {later} are there after 80 s",
            pods.len()
        ),
    )
}

/// Pods work only in space.
fn on_the_ground() -> Result<String, String> {
    let mut drive = Drive::new(COURIER, [-6.5, -0.6, 2.2], false)?;
    drive.enter(0);
    drive.seated(0)?;
    drive.run(Command::default(), 1.0);
    drive.notices();
    drive.step(ejecting(), None);
    let told = drive.notices();
    drive.seated(0)?;
    check(
        told == [Notice::CannotUse],
        format!("the pilot stays in the seat and is told {told:?}"),
    )
}

/// The crew of a ship leaves it. `between` runs in the middle of each part.
fn whole(raid: &mut Raid, between: fn(&mut Raid) -> Result<(), String>) -> Result<(), String> {
    raid.press(&[(MATE, ejecting())]);
    between(raid)?;
    raid.run(TickInput::default(), 0.5);
    raid.press(&[(OWNER, ejecting())]);
    between(raid)?;
    raid.run(TickInput::default(), 1.0);
    between(raid)?;
    raid.run(TickInput::default(), 1.0);
    Ok(())
}

fn repeats() -> Result<String, String> {
    let place = [6.4, -1.7];
    let mut plain = Raid::with_mate(place)?;
    plain.recording = Some(UniverseRecording::start(&mut plain.drive.universe));
    whole(&mut plain, |_| Ok(()))?;
    let mut saved = Raid::with_mate(place)?;
    whole(&mut saved, Raid::reload)?;
    let mut turned = Raid::with_mate(place)?;
    turned.backwards = true;
    whole(&mut turned, |_| Ok(()))?;
    let left = pods_of(&mut plain.drive, plain.ship)?;
    let (is_same, says) = plain.is_like([&saved, &turned])?;
    check(is_same && left == 0, says)
}

/// Two players hold the key for the pods while their ship lands and while it takes off. One is in
/// the seat of the pilot, and the other one stands beside a pod inside of the ship. Nobody gets
/// out, and both are in the area with the ship afterwards. Back in space the pods work again.
fn during_a_landing() -> Result<String, String> {
    let mut trip = Trip::new(true)?;
    let site = id(SITE);
    // The second player does not stay at one place.
    trip.stood = None;
    trip.walks([6.4, -1.7])?;
    let tries = |trip: &mut Trip, who: &[Seat]| -> Result<Vec<(Seat, Notice)>, String> {
        trip.heard.clear();
        for command in [ejecting(), Command::default()] {
            let mut input = TickInput::default();
            for seat in who {
                input.insert(*seat, command);
            }
            trip.tick(&input)?;
        }
        trip.heard.sort_by_key(|(seat, _)| *seat);
        Ok(std::mem::take(&mut trip.heard))
    };
    let homes = |trip: &Trip| {
        let universe = &trip.drive.universe;
        [PILOT, GUEST].map(|seat| universe.seat_cell(seat))
    };
    trip.goes(Goal::Land(site))?;
    trip.until_told(10.0, TravelStep::Descending(site))?;
    let down = tries(&mut trip, &[PILOT, GUEST])?;
    trip.open_field()?;
    trip.until_told(20.0, TravelStep::Landed(site))?;
    trip.fly(Command::default(), 1.0)?;
    trip.is_steered()?;
    let landed = homes(&trip);
    trip.goes(Goal::Launch)?;
    trip.until_told(10.0, TravelStep::Launched(site))?;
    let up = tries(&mut trip, &[PILOT, GUEST])?;
    trip.until_told(20.0, TravelStep::Risen(id(DANTOOINE)))?;
    trip.fly(Command::default(), 1.0)?;
    let ship = trip.ship;
    let had = pods_of(&mut trip.drive, ship)?;
    let free = tries(&mut trip, &[GUEST])?;
    let left = pods_of(&mut trip.drive, ship)?;
    let refused = [(PILOT, Notice::StaysAboard), (GUEST, Notice::StaysAboard)];
    check(
        down == refused
            && landed == [Some(FIELD), Some(ABOARD)]
            && up == refused
            && free.is_empty()
            && [had, left] == [2, 1],
        format!(
            "on the way down the key said {down:?}, and on the way up {up:?}. After the landing the two players were in the cells {landed:?}. In space the player inside of the ship left in a pod. The ship had {had} pods before that and {left} after it. {free:?}"
        ),
    )
}

/// A mod's courier breaks up half a second after nobody is in its seats. It does not do this while
/// the pilot stands in its room.
fn seats_are_empty() -> Result<String, String> {
    let fields = "[fields]\nbreaks_up_ms = 500\nbreaks_up_empty = true";
    let drive = Drive::in_level(void_with(COURIER, fields)?, true)?;
    let mut voyage = Voyage::from_drive(drive, GAP_M, 4.0)?.with_insides()?;
    voyage.stands_up()?;
    let ship = voyage.drive.craft;
    voyage.drive.run(Command::default(), 2.0);
    let is_there = voyage.drive.universe.craft(ship).is_some();
    voyage.stands_in(ABOARD)?;
    voyage.drive.enter(0);
    let sits = voyage.drive.seated(0);
    check(
        is_there && sits.is_ok(),
        format!(
            "2 s after the pilot stood up the ship was still there: {is_there}. The pilot could sit down again: {sits:?}"
        ),
    )
}

pub fn probes() -> Checks {
    vec![
        ("a pilot leaves a ship in a pod", from_the_seat()),
        ("a crew leaves from the inside of a ship", from_inside()),
        (
            "a ship keeps its pod when nobody can use it",
            keeps_its_pod(),
        ),
        ("a pod docks at a station", at_a_station()),
        ("wrecks break up", breaks_up()),
        ("somebody without a pod drifts in space", drifts()),
        ("AI crews leave their wrecks", ai_crews_leave()),
        ("a crew waits for its player", crews_wait_for_players()),
        ("no pod leaves a ship on the ground", on_the_ground()),
        ("no pod leaves a ship that is landing", during_a_landing()),
        (
            "a ship with somebody in its room does not break up",
            seats_are_empty(),
        ),
        (
            "an escape that is saved, turned round and replayed",
            repeats(),
        ),
    ]
}
