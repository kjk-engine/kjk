//! Checks of the turrets of ships, of the AI gunners who fire them, and of what a ship
//! does when its pilot is not there.

use std::collections::BTreeMap;
use std::sync::Arc;

use collision::{BoxWorld, Solid};
use record::parse_record_toml;
use sim::action::{Action, CraftOrder};
use sim::moves::view_angles;
use sim::notice::Notice;
use sim::probe::{Checks, check};
use sim::{
    Command, StepReason, TickInput, Universe, UniverseHead, UniverseLoadPolicy, WorldConfig,
    buttons,
};
use sim_core::craft::CraftRequest;
use sim_core::events::topics;
use sim_core::math::{scale, sub};
use sim_core::{InternId, PartInstanceId, SimId};
use sim_world::combat::sheet::factions;
use sim_world::craft::{CraftPilot, CraftShot, CraftSystems, Presence};
use vehicle_api::{aimed, apart};

use crate::docks::{ABOARD, FLOOR_M, Locks, frame_of, level_of, shuts, void_with};
use crate::guns::{Fight, WHOLE, put, put_as};
use crate::orders::{self, Mods};
use crate::parts::change_of;
use crate::{
    BIKE, COURIER, Drive, PLAYER, TICK_MS, TICKS_A_SECOND, checked, ground, length, level_on,
    vehicles,
};

pub(crate) const FREIGHTER: &str = "kjk.vehicles:vehicle/freighter";
const REGULAR: &str = "kjk.vehicles:pilot/regular";
const GUNSHIP: &str = "kjk.vehicles:loadout/freighter_gunship";
const FRIGATE: &str = "kjk.vehicles:vehicle/frigate";

/// A freighter whose pilot fires missiles.
const LAUNCHING: &str = r#"
schema = 1

[[records]]
record = "kjk.vehicles:vehicle/freighter"
[records.fields.loadout]
gun_front = "kjk.vehicles:part/missile_launcher"
"#;

/// The seats of the freighter, and the places of its guns in the list of its parts.
const PILOT: u8 = 0;
pub(crate) const TOP: u8 = 2;
pub(crate) const TOP_GUN: u8 = 1;
const BOTTOM_GUN: u8 = 2;

/// The player in the seat `seat` of a freighter in open space. The freighter is turned
/// to the left by `yaw` degrees.
pub(crate) fn aboard(seat: u8, yaw: f32) -> Result<Fight, String> {
    let drive = Drive::on_foot(BoxWorld::new(), vehicles()?, true)?;
    aboard_of(drive, seat, yaw)
}

/// The same for a player who is alone in a level already.
pub(crate) fn aboard_of(mut drive: Drive, seat: u8, yaw: f32) -> Result<Fight, String> {
    let soles = crate::soles(&drive.character()?);
    let at = {
        let vehicle = (drive.catalog().vehicle(InternId::of(FREIGHTER))).ok_or("no freighter")?;
        let seat = vehicle.seats[usize::from(seat)].record.at;
        let way = vehicle_api::turned([yaw, 0.0, 0.0]).turn_f32(seat);
        [
            soles[0] - way[0],
            soles[1] - way[1],
            soles[2] - way[2] + 0.6,
        ]
    };
    drive.craft = put_as(&mut drive, FREIGHTER, at, (yaw, [0.0; 3]), |_| {})?;
    let mut fight = Fight { drive };
    fight.drive.enter(seat);
    fight.drive.seated(seat)?;
    Ok(fight)
}

/// A courier that an enemy flies, `at` metres from the player's ship.
pub(crate) fn enemy(fight: &mut Fight, at: [f32; 3], yaw: f32) -> Result<SimId, String> {
    let middle = fight.middle()?;
    let at = std::array::from_fn(|axis| middle[axis] + at[axis]);
    let pilot = CraftPilot::new(InternId::of(REGULAR), factions::HOSTILE_1);
    put(
        &mut fight.drive,
        COURIER,
        at,
        (yaw, [0.0; 3]),
        (WHOLE, Some(pilot)),
    )
}

/// A player who looks up and to the left by so many degrees.
fn looking(up: f32, left: f32) -> Command {
    Command {
        angles: view_angles(-up, left),
        ..Command::default()
    }
}

/// The shots that were fired in the last tick from the player's ship.
pub(crate) fn fired(fight: &mut Fight) -> Result<Vec<CraftShot>, String> {
    let own = fight.drive.craft;
    let now = fight.drive.snapshot()?;
    let fresh = |shot: &CraftShot| shot.shooter == own && shot.start_ms == now.time_ms;
    Ok(now.shots.iter().copied().filter(fresh).collect())
}

/// Where the turrets of the seat `nth` point, along the axes of the ship.
pub(crate) fn aim(fight: &mut Fight, nth: u8) -> Result<[f32; 3], String> {
    let seats = fight.drive.state()?.seats.ok_or("no seats")?;
    Ok(aimed(seats.0[usize::from(nth)].aim))
}

/// The turret follows the view as fast as it can turn. The ship points to the left, and
/// the player looks to the left too, so the turret points to the front in the end.
fn follows_view() -> Result<String, String> {
    let mut fight = aboard(TOP, 90.0)?;
    let behind = looking(10.0, -90.0);
    fight.drive.run(behind, 2.5);
    let back = aim(&mut fight, TOP)?;
    let start = apart(back, [-1.0, 0.0, 0.0]);
    let front = looking(10.0, 90.0);
    fight.drive.run(front, 0.5);
    let turned = apart(back, aim(&mut fight, TOP)?);
    fight.drive.run(front, 2.0);
    let end = apart(aim(&mut fight, TOP)?, vehicle_api::facing(10.0, 0.0));
    // The shots go where the player looks, which is along +Y of the cell.
    let command = Command {
        buttons: buttons::ATTACK,
        ..front
    };
    let mut worst = 0.0_f32;
    let mut count = 0;
    for _ in 0..TICKS_A_SECOND {
        fight.drive.step(command, None);
        for shot in fired(&mut fight)? {
            let own = fight.drive.body()?.body.vel;
            let way = sub(shot.vel, own);
            worst = worst.max(apart(way, vehicle_api::facing(10.0, 90.0)));
            count += 1;
        }
    }
    check(
        (start - 10.0).abs() < 0.1
            && (45.0..=51.0).contains(&turned)
            && end < 0.02
            && count >= 5
            && worst < 0.1,
        format!(
            "it turned {turned:.1} degrees in half a second and ended {end:.3} degrees from the view. {count} shots went at most {worst:.3} degrees past it"
        ),
    )
}

/// A turret does not fire at what is outside of its arc. The one on top of the ship
/// cannot look down through its own hull.
fn stays_in_arc() -> Result<String, String> {
    let mut fight = aboard(TOP, 0.0)?;
    let mut counts = [0; 2];
    for (count, up) in counts.iter_mut().zip([-40.0, -3.0]) {
        let command = Command {
            buttons: buttons::ATTACK,
            ..looking(up, 30.0)
        };
        fight.drive.run(looking(up, 30.0), 1.5);
        for _ in 0..TICKS_A_SECOND {
            fight.drive.step(command, None);
            *count += fired(&mut fight)?.len();
        }
    }
    check(
        counts[0] == 0 && counts[1] > 0,
        format!(
            "{} shots 40 degrees below the horizon, and {} shots 3 degrees below it",
            counts[0], counts[1]
        ),
    )
}

/// What the crew of the player's ship did to an enemy.
struct Defended {
    seconds: f32,
    /// How many shots each of the turrets fired: the top one and the bottom one.
    fired: [usize; 2],
    hits: i32,
}

/// Runs until `foe` is out of action or `most_s` are over.
fn defended(
    fight: &mut Fight,
    foe: SimId,
    most_s: f32,
    command: Command,
) -> Result<Defended, String> {
    let whole = fight.hull(foe)?;
    let mut did = Defended {
        seconds: 0.0,
        fired: [0; 2],
        hits: 0,
    };
    while fight.hull(foe)? > 0 && did.seconds < most_s {
        fight.drive.step(command, None);
        did.seconds += TICK_MS as f32 / 1_000.0;
        for shot in fired(fight)? {
            did.fired[0] += usize::from(shot.gun == TOP_GUN);
            did.fired[1] += usize::from(shot.gun == BOTTOM_GUN);
        }
    }
    did.hits = (whole - fight.hull(foe)?) / 25;
    Ok(did)
}

/// The crew fires both turrets at an enemy who attacks the ship, while the player in
/// the pilot's seat does nothing.
fn crew_defends() -> Result<String, String> {
    let mut fight = aboard(PILOT, 0.0)?;
    let foe = enemy(&mut fight, [1_500.0, 800.0, 100.0], 210.0)?;
    let did = defended(&mut fight, foe, 60.0, Command::default())?;
    let shots: usize = did.fired.iter().sum();
    let own = fight.systems(fight.drive.craft)?.hull;
    check(
        fight.hull(foe)? == 0 && did.fired.iter().all(|shots| *shots > 0) && own > 0,
        format!(
            "the enemy was out of action after {:.0} s. {} of {shots} shots hit, {} from the top turret and {} from the bottom one. The ship has {own} points left",
            did.seconds, did.hits, did.fired[0], did.fired[1]
        ),
    )
}

/// The gunners of the crew fire at the part of the enemy that the pilot aims at.
fn crew_aims_at_a_part() -> Result<String, String> {
    let own = [(
        "probe.turrets".to_string(),
        parse_record_toml(LAUNCHING, "probe.rec.toml")?,
    )];
    let records = vehicle_builtin::records()?.with(&own)?;
    let drive = Drive::on_foot(BoxWorld::new(), checked(&records)?, true)?;
    let mut fight = aboard_of(drive, PILOT, 0.0)?;
    let middle = fight.middle()?;
    // The enemy shows its side, does not move and does not fire. A gunner fires at what is less than
    // 768 m away.
    let at = [middle[0] + 600.0, middle[1], middle[2] + 100.0];
    let foe = put_as(&mut fight.drive, FRIGATE, at, (90.0, [0.0; 3]), |craft| {
        let pilot = CraftPilot::new(InternId::of(REGULAR), factions::HOSTILE_1);
        craft.pilot = Some(pilot);
        let parts = craft.systems.iter_mut().flat_map(|own| &mut own.parts);
        parts.for_each(|part| part.on = false);
    })?;
    // How far the top turret points away from the middle of the enemy and from its engine.
    let engine = InternId::of("engine_left");
    let off = |fight: &mut Fight| -> Result<[f32; 2], String> {
        let own = fight.drive.body()?.body;
        let points = aim(fight, TOP)?;
        let there = fight.drive.universe.craft(foe).and_then(|craft| craft.body);
        let there = there.ok_or("the enemy is gone")?.body;
        let frigate = fight.drive.catalog().vehicle(InternId::of(FRIGATE));
        let frigate = frigate.ok_or("no frigate")?;
        Ok([None, Some(engine)].map(|part| {
            let way = frigate.aimed_at(&there, part).pos.minus(own.pos);
            let way = scale(way, 1.0 / length(way));
            apart(own.rot.inverse().turn_f32(way), points)
        }))
    };
    fight.wait(4.0);
    let before = off(&mut fight)?;
    fight.drive.notices();
    let order = Action::OrderCraft(CraftOrder::Aim {
        hardpoint: Some(engine),
    });
    fight.drive.step(Command::default(), Some(order));
    let is_taken = !fight.drive.notices().contains(&Notice::CannotUse);
    fight.wait(2.0);
    let after = off(&mut fight)?;
    check(
        is_taken && before[0] < 1.5 && before[1] > 3.0 && after[0] > 3.0 && after[1] < 1.5,
        format!(
            "the top turret points {:.1} degrees away from the middle of the enemy and {:.1} from its engine. After the order it is {:.1} and {:.1}, and the order was taken: {is_taken}",
            before[0], before[1], after[0], after[1]
        ),
    )
}

/// A player in the seat of a turret has it alone. The crew keeps the other one, and the
/// ship's own pilot flies, because nobody is in the pilot's seat.
fn player_keeps_turret() -> Result<String, String> {
    let mut fight = aboard(TOP, 0.0)?;
    let foe = enemy(&mut fight, [1_500.0, 800.0, -100.0], 210.0)?;
    let start = fight.middle()?;
    let did = defended(&mut fight, foe, 20.0, looking(80.0, 0.0))?;
    let moved = length(sub(fight.middle()?, start));
    let pilot = fight.drive.state()?.pilot.ok_or("nobody flies the ship")?;
    let seats = fight.drive.state()?.seats.ok_or("no seats")?;
    let players: Vec<bool> = (seats.0.iter())
        .map(|seat| seat.player == Presence::Here)
        .collect();
    check(
        did.fired[0] == 0
            && did.fired[1] > 0
            && pilot.stands_in
            && pilot.party
            && moved > 100.0
            && players == [false, false, true, false, false],
        format!(
            "the player's turret fired {} shots, and the other one {}. The ship flew {moved:.0} m by itself",
            did.fired[0], did.fired[1]
        ),
    )
}

/// The player of the pilot loses the connection. The freighter's own pilot takes over,
/// goes on with the fight and hands the ship back. A courier has no such pilot and
/// waits.
fn takes_over() -> Result<String, String> {
    let mut fight = aboard(PILOT, 0.0)?;
    let foe = enemy(&mut fight, [3_000.0, 200.0, 0.0], 180.0)?;
    fight.drive.run(Command::default(), 1.0);
    let before = fight.drive.state()?.pilot;
    let lost = TickInput::default();
    for _ in 0..3 * TICKS_A_SECOND {
        fight.drive.tick(&lost);
    }
    let away = fight.drive.state()?;
    let pilot = away.pilot.ok_or("nobody took over")?;
    let player = away.seats.ok_or("no seats")?.0[usize::from(PILOT)].player;
    let speed = length(away.body.ok_or("no body")?.body.vel);
    fight.drive.run(Command::default(), 0.1);
    let after = fight.drive.state()?.pilot;

    let mut other = Fight::new()?;
    other.drive.run(crate::ahead(1.0), 2.0);
    let fast = length(other.drive.body()?.body.vel);
    for _ in 0..10 * TICKS_A_SECOND {
        other.drive.tick(&lost);
    }
    let slow = length(other.drive.body()?.body.vel);
    let waits = other.drive.state()?.pilot.is_none() && other.drive.seat()? == Some(PILOT);
    check(
        before.is_none()
            && pilot.stands_in
            && pilot.target == Some(foe)
            && player == Presence::Away(3 * TICKS_A_SECOND as u32 * TICK_MS)
            && speed > 20.0
            && after.is_none()
            && fast > 50.0
            && slow < 1.0
            && waits,
        format!(
            "the freighter's pilot attacked at {speed:.0} m/s and left again. The courier slowed down from {fast:.0} to {slow:.1} m/s"
        ),
    )
}

/// The deck of the freighter.
const DECK: [[f32; 3]; 2] = [[-16.0, -8.0, FLOOR_M - 0.5], [17.0, 8.0, FLOOR_M]];

/// The only player gets up from the pilot's seat and stands in the ship. The freighter's own
/// pilot then flies and fights, and it hands the ship back when the player sits down.
fn flies_alone() -> Result<String, String> {
    let mut fight = aboard(PILOT, 0.0)?;
    let ship = fight.drive.craft;
    let catalog = Arc::clone(fight.drive.level.vehicles());
    let deck = BoxWorld::new().with(Solid::level(DECK[0], DECK[1]));
    let inside = level_of("inside", deck, &catalog);
    let (frame, config) = (frame_of(ABOARD, ship), WorldConfig::one_seat());
    (fight.drive.universe).activate_cell(ABOARD, frame, inside, config)?;
    let foe = enemy(&mut fight, [3_000.0, 200.0, 0.0], 180.0)?;
    fight.drive.run(Command::default(), 0.5);
    let before = fight.drive.state()?.pilot;
    let start = fight.middle()?;
    let leave = Command {
        buttons: buttons::USE,
        ..Command::default()
    };
    fight.drive.step(leave, None);
    fight.drive.run(Command::default(), 8.0);
    let home = fight.drive.universe.seat_cell(PLAYER);
    let pilot = fight.drive.state()?.pilot.ok_or("nobody flies the ship")?;
    let moved = length(sub(fight.middle()?, start));
    fight.drive.enter(PILOT);
    fight.drive.seated(PILOT)?;
    fight.drive.run(Command::default(), 0.1);
    let after = fight.drive.state()?.pilot;
    check(
        before.is_none()
            && home == Some(ABOARD)
            && pilot.stands_in
            && pilot.party
            && pilot.target == Some(foe)
            && moved > 50.0
            && after.is_none(),
        format!(
            "the player stood in {home:?}, and the ship flew {moved:.0} m by itself and attacked the enemy: {}. It handed the ship back: {}",
            pilot.target == Some(foe),
            after.is_none()
        ),
    )
}

/// A bike that goes away when its driver loses the connection.
const SHORT_STAY: &str = r#"
schema = 1

[[records]]
record = "kjk.vehicles:vehicle/speeder_bike"
[records.fields]
on_disconnect = "despawn"
despawn_after_s = 3
"#;

/// A vehicle with the policy `despawn` is removed after its time. The driver stays where
/// the vehicle was. A driver who comes back earlier keeps it.
fn goes_away() -> Result<String, String> {
    let own = [(
        "probe.stay".to_string(),
        parse_record_toml(SHORT_STAY, "short_stay.rec.toml")?,
    )];
    let catalog = checked(&vehicle_builtin::records()?.with(&own)?)?;
    let mut drive = Drive::with(BIKE, [0.0, 2.0, 0.9], false, (ground(), catalog))?;
    drive.enter(0);
    drive.seated(0)?;
    let lost = TickInput::default();
    let wait = |drive: &mut Drive, seconds: f32| {
        for _ in 0..(seconds * TICKS_A_SECOND as f32) as u64 {
            drive.tick(&lost);
        }
    };
    wait(&mut drive, 2.5);
    drive.run(Command::default(), 0.5);
    wait(&mut drive, 2.5);
    let stays = drive.seat()? == Some(0);
    let at = crate::soles(&drive.character()?);
    wait(&mut drive, 1.0);
    let craft = drive.craft;
    let is_gone = drive
        .universe
        .craft(craft)
        .and_then(|craft| craft.body)
        .is_none();
    drive.run(crate::ahead(1.0), 1.0);
    let walked = length(sub(crate::soles(&drive.character()?), at));
    let player = drive.player;
    let is_free = (drive.universe.craft(player)).is_none_or(|state| state.attached.is_none());
    check(
        stays && is_gone && is_free && walked > 1.0,
        format!("the bike left after 3 s, and its driver walked on for {walked:.1} m"),
    )
}

/// A mod chooses with this component what happens without the pilot.
const ASKS: &str = r#"
[fields]
disconnect_by = "probe.locks:hatch"
despawn_after_s = 1
"#;

/// A mod chooses for each vehicle what happens when the pilot loses the connection, and it can
/// change this while the pilot is away. The record of the freighter says `ai`, and that of the
/// bike says `wait`.
fn chosen_by_a_mod() -> Result<String, String> {
    let lost = TickInput::default();
    let away = |drive: &mut Drive| {
        for _ in 0..2 * TICKS_A_SECOND {
            drive.tick(&lost);
        }
    };
    let drive = Drive::in_level(void_with(FREIGHTER, ASKS)?, true)?;
    let mut fight = aboard_of(drive, PILOT, 0.0)?;
    let mut has_pilot = Vec::new();
    for state in [0, 1, 2] {
        shuts(&mut fight.drive, state)?;
        away(&mut fight.drive);
        has_pilot.push(fight.drive.state()?.pilot.is_some());
    }
    let text = format!("schema = 1\nrecord = \"{BIKE}\"\n{ASKS}");
    let own = [(
        "probe.stay".to_string(),
        parse_record_toml(&text, "asks.rec.toml")?,
    )];
    let catalog = checked(&vehicle_builtin::records()?.with(&own)?)?;
    let level = level_on(ground(), catalog)?.with_mods(Some(Arc::new(Locks)));
    let mut drive = Drive::in_level(level, false)?;
    drive.craft = put_as(&mut drive, BIKE, [0.0, 2.0, 0.9], (0.0, [0.0; 3]), |_| {})?;
    drive.enter(0);
    drive.seated(0)?;
    let mut is_there = Vec::new();
    for state in [0, 3] {
        shuts(&mut drive, state)?;
        away(&mut drive);
        let bike = drive.universe.craft(drive.craft);
        is_there.push(bike.is_some_and(|bike| bike.body.is_some()));
    }
    check(
        has_pilot == [true, false, true] && is_there == [true, false],
        format!(
            "the freighter's own pilot flies with the values 0, 1 and 2: {has_pilot:?}. The bike is there with 0 and 3: {is_there:?}"
        ),
    )
}

/// A mod created the vehicle that is removed. The list of what the mods created forgets it, because
/// a server would keep it in every saved game.
fn is_forgotten() -> Result<String, String> {
    let own = [(
        "probe.stay".to_string(),
        parse_record_toml(SHORT_STAY, "short_stay.rec.toml")?,
    )];
    let catalog = checked(&vehicle_builtin::records()?.with(&own)?)?;
    let mods = Mods::new(1);
    let level = level_on(ground(), catalog)?.with_mods(Some(mods.hooks()));
    let mut drive = Drive::in_level(level, false)?;
    let new = orders::new(BIKE, drive.player, [0.0, 2.0, 0.9]);
    let heard = mods.ask(&mut drive, 0, vec![CraftRequest::Create(new)]);
    let made = heard.of(topics::VEHICLE_CREATED);
    let bike = made.iter().find_map(|event| event.actors[0]);
    drive.craft = bike.ok_or("the mod got no bike")?;
    drive.enter(0);
    drive.seated(0)?;
    let is_known = |drive: &Drive| {
        let mods = &drive.universe.campaign().scripts.mods;
        mods.made.contains_key(&drive.craft.0)
    };
    let before = is_known(&drive);
    for _ in 0..4 * TICKS_A_SECOND {
        drive.tick(&TickInput::default());
    }
    let craft = drive.craft;
    let is_gone = drive.universe.craft(craft).and_then(|craft| craft.body);
    let after = is_known(&drive);
    check(
        before && is_gone.is_none() && !after,
        format!(
            "the mod's bike was in the list: {before}. It is gone, and it is in the list: {after}"
        ),
    )
}

/// A saved fight with gunners goes on in the same way.
fn goes_on() -> Result<String, String> {
    let mut fight = aboard(PILOT, 0.0)?;
    enemy(&mut fight, [1_200.0, 500.0, 0.0], 200.0)?;
    fight.wait(3.0);
    let head = fight.drive.universe.to_head().encode();
    let level = fight.drive.level.clone();
    let head = UniverseHead::decode(&head).map_err(|error| error.to_string())?;
    let mut saved = Universe::from_head(&head, |_| level.clone(), UniverseLoadPolicy::default())
        .map_err(|error| error.to_string())?
        .universe;
    let mut input = TickInput::default();
    input.insert(PLAYER, Command::default());
    let mut shots = 0;
    for _ in 0..6 * TICKS_A_SECOND {
        let own = fight.drive.step(Command::default(), None);
        let tick = fight.drive.tick;
        let step = saved.step(tick, &input, TICK_MS, StepReason::Authority);
        if step.universe_hash() != own.universe_hash() {
            return Err(format!("the loaded game differs in tick {tick}"));
        }
        shots += fired(&mut fight)?.len();
    }
    check(
        shots > 20,
        format!("the same for 750 ticks, in which the ship fired {shots} shots"),
    )
}

/// A gunner who fires only at ships that are very close.
const SHORT_SIGHTED: &str = r#"
schema = 1
record = "probe.turrets:gunner/short_sighted"
[fields]
range_share = 0.05
"#;

/// A script gives a turret another gunner, and later the one of the record again.
fn another_gunner() -> Result<String, String> {
    const CHANGES: &str = r#"
    object oShip = GetFirstVehicle();
    SetVehicleGunner(oShip, "gunner_top", "probe.turrets:gunner/short_sighted");
    SetVehicleGunner(oShip, "gunner_bottom", "kjk.vehicles:gunner/veteran");
    SetVehicleGunner(oShip, "gunner_bottom", "probe.turrets:gunner/nobody");
    SetVehicleGunner(oShip, "pilot", "kjk.vehicles:gunner/veteran");
    "#;
    const BACK: &str = r#"SetVehicleGunner(GetFirstVehicle(), "gunner_top", "");"#;
    let own = parse_record_toml(SHORT_SIGHTED, "short_sighted.rec.toml")?;
    let records = vehicle_builtin::records()?.with(&[("probe.turrets".to_string(), own)])?;
    let scripts = [("changes", CHANGES), ("back", BACK)];
    let level = crate::scripts::level(BoxWorld::new(), checked(&records)?, &scripts, Vec::new())?;
    let mut fight = aboard_of(Drive::in_level(level, true)?, PILOT, 0.0)?;
    fight.drive.script("changes")?;
    let refused = fight.drive.log("gunner refused").len();
    let gunners = |fight: &mut Fight| -> Result<Vec<Option<InternId>>, String> {
        let seats = fight.drive.state()?.seats.ok_or("no seats")?;
        Ok(seats.0.iter().map(|seat| seat.gunner).collect())
    };
    let chosen = gunners(&mut fight)?;
    let named = |name: &str| Some(InternId::of(name));
    let wanted = [
        None,
        None,
        named("probe.turrets:gunner/short_sighted"),
        named("kjk.vehicles:gunner/veteran"),
        None,
    ];
    // The guns reach 960 m, and both turrets can point at an enemy at the height of the ship.
    let foe = enemy(&mut fight, [700.0, 350.0, -20.0], 210.0)?;
    let first = defended(&mut fight, foe, 3.0, Command::default())?;
    let kept = crate::goes_on_in(&mut fight.drive, Command::default())?;
    fight.drive.script("back")?;
    let left = gunners(&mut fight)?[usize::from(TOP)];
    let then = defended(&mut fight, foe, 20.0, Command::default())?;
    check(
        chosen == wanted
            && refused == 2
            && first.fired[0] == 0
            && first.fired[1] > 0
            && left.is_none()
            && then.fired[0] > 0,
        format!(
            "with a gunner who fires only at close ships the top turret fired {} shots in 3 s and the other one {}. With its own gunner the top turret fired {} shots. {refused} changes were refused, and a loaded game is {kept}",
            first.fired[0], first.fired[1], then.fired[0]
        ),
    )
}

/// A turret of a workshop has places for two guns. Each gun is a part of its own, goes around the
/// turret when it turns, and stops with the turret. A new turret comes with its usual guns.
fn guns_on_a_turret() -> Result<String, String> {
    let mut fight = aboard(TOP, 0.0)?;
    let own = fight.drive.craft;
    let catalog = Arc::clone(fight.drive.level.vehicles());
    let named = catalog.named(InternId::of(GUNSHIP));
    let (vehicle, parts) = named.ok_or("no freighter with a modular turret")?;
    let mut number = 100;
    change_of(&mut fight, own, |systems| {
        let numbers = || {
            number += 1;
            PartInstanceId(number)
        };
        if catalog.refit(vehicle, systems, parts, numbers).is_err() {
            systems.parts.clear();
        }
    })?;
    // Up and to the left of the ship, which points to the front of the cell.
    let command = Command {
        buttons: buttons::ATTACK,
        ..looking(10.0, 90.0)
    };
    fight.drive.run(looking(10.0, 90.0), 3.0);
    let volley = |fight: &mut Fight| -> Result<BTreeMap<InternId, [f32; 3]>, String> {
        let mut muzzles = BTreeMap::new();
        for _ in 0..TICKS_A_SECOND {
            fight.drive.step(command, None);
            let body = fight.drive.body()?.body;
            for shot in fired(fight)? {
                let from = shot.from.minus(body.pos);
                muzzles.insert(shot.kind, body.rot.inverse().turn_f32(from));
            }
        }
        Ok(muzzles)
    };
    let muzzles = volley(&mut fight)?;
    let kinds = ["light_ion", "light_laser"].map(|name| {
        let kind = InternId::of(&format!("kjk.vehicles:shot/{name}"));
        muzzles.get(&kind).copied()
    });
    let [Some(left), Some(right)] = kinds else {
        return Err(format!("the guns fired {muzzles:?}"));
    };
    // The gun on the left of the turret is behind the other one when the turret points to the
    // left.
    let between = sub(right, left);
    let turns = (between[0] - 0.9).abs() < 0.05 && between[1].abs() < 0.05;
    let systems = |fight: &mut Fight| fight.drive.state()?.systems.ok_or("no parts".to_string());
    let top = InternId::of("turret_top");
    let whole = systems(&mut fight)?;
    let sold = catalog.with_part(vehicle, &whole, (top, None));
    let sold = sold.map_err(|misfits| format!("{misfits:?}"))?;
    let gone = sold.keys().all(|at| !at.starts_with("turret_top"));
    let again = (top, Some(InternId::of("kjk.vehicles:part/modular_turret")));
    let again = catalog.with_part(vehicle, &whole, again);
    let again = again.map_err(|misfits| format!("{misfits:?}"))?;
    let usual =
        (again.get("turret_top/left")).is_some_and(|part| part.ends_with("light_laser_cannon"));
    let left_gun = InternId::of("turret_top/left");
    let place = vehicle.place_in(&whole, left_gun).ok_or("no place")?.id;
    let swap = (
        left_gun,
        Some(InternId::of("kjk.vehicles:part/modular_turret")),
    );
    let refused = catalog.with_part(vehicle, &whole, swap).is_err();
    let worth = [top, place].map(|at| -catalog.price(&whole, (at, None), 1.0));
    change_of(&mut fight, own, |systems| {
        for part in &mut systems.parts {
            if part.hardpoint == top {
                part.integrity = 0;
            }
        }
    })?;
    let after = volley(&mut fight)?.len();
    check(
        turns && gone && usual && refused && after == 0 && worth[0] > worth[1] && worth[1] > 0,
        format!(
            "the ion gun fires from {left:?} and the laser from {right:?}. Without the turret both guns are gone {gone}, a new turret has its usual guns {usual}, a turret on a turret is refused {refused}, the turret with its guns is worth {} credits and one gun {}, and {after} kinds of shots come from a destroyed turret",
            worth[0], worth[1]
        ),
    )
}

/// A turret and its usual guns are together worth the price of the turret, whether they are sold
/// as a whole or one by one. That also goes for a turret of a mod that has a lower price than its
/// guns. Another gun on it is worth its own price.
fn pieces_of_a_turret() -> Result<String, String> {
    const TURRET: &str = "kjk.vehicles:part/modular_turret";
    const LASER: &str = "kjk.vehicles:part/light_laser_cannon";
    const ION: &str = "kjk.vehicles:part/light_ion_cannon";
    let cheap = format!("schema = 1\nrecord = \"{TURRET}\"\n[fields]\nprice = 1000\n");
    let cheap = record::parse_record_toml(&cheap, "cheap.rec.toml")?;
    let cheap = vehicle_builtin::records()?.with(&[("probe.cheap".to_string(), cheap)])?;
    let top = InternId::of("turret_top");
    let mut seen = Vec::new();
    for catalog in [vehicles()?, crate::checked(&cheap)?] {
        let price = |name: &str| {
            catalog
                .part(InternId::of(name))
                .map(|part| part.record.price)
        };
        let (Some(turret), Some(ion)) = (price(TURRET), price(ION)) else {
            return Err("a part is gone".into());
        };
        let named = catalog.named(InternId::of(GUNSHIP));
        let (vehicle, parts) = named.ok_or("no freighter with a modular turret")?;
        let with = |left: &str| -> Result<CraftSystems, String> {
            let mut parts = parts.clone();
            parts.insert("turret_top".into(), TURRET.into());
            parts.insert("turret_top/left".into(), left.into());
            parts.insert("turret_top/right".into(), LASER.into());
            let mut systems = CraftSystems::default();
            let mut number = 0;
            let numbers = || {
                number += 1;
                PartInstanceId(number)
            };
            (catalog.refit(vehicle, &mut systems, &parts, numbers))
                .map_err(|misfits| format!("{misfits:?}"))?;
            Ok(systems)
        };
        let worth =
            |systems: &CraftSystems, at| i64::from(-catalog.price(systems, (at, None), 1.0));
        let (mut usual, other) = (with(LASER)?, with(ION)?);
        let whole = worth(&usual, top);
        let mut pieces = 0;
        for at in ["turret_top/left", "turret_top/right"] {
            let place = vehicle.place_in(&usual, InternId::of(at));
            let place = place.ok_or("no place for a gun")?.id;
            pieces += worth(&usual, place);
            usual.parts.retain(|part| part.hardpoint != place);
        }
        pieces += worth(&usual, top);
        let place = vehicle.place_in(&other, InternId::of("turret_top/left"));
        let place = place.ok_or("no place for a gun")?.id;
        let gun = worth(&other, place);
        seen.push((i64::from(turret), whole, pieces, gun == i64::from(ion)));
    }
    let is_right = |(price, whole, pieces, gun): &(i64, i64, i64, bool)| {
        whole == price && (price - 2..=*price).contains(pieces) && *gun
    };
    check(
        seen.len() == 2 && seen.iter().all(is_right),
        format!(
            "the price of a turret, what it is worth with its usual guns, what the pieces are worth one by one, and whether another gun is worth its price: {seen:?}"
        ),
    )
}

/// The directions of a turret and their steps fit together.
fn keeps_directions() -> Result<String, String> {
    let mut worst = 0.0_f32;
    for up in [-85.0, -40.0, -5.0, 0.0, 12.5, 60.0, 89.0] {
        for left in [-179.0, -90.0, -33.0, 0.0, 45.0, 135.0, 180.0] {
            let way = vehicle_api::facing(up, left);
            worst = worst.max(apart(way, aimed(vehicle_api::aim_at(scale(way, 3.0)))));
        }
    }
    let from = vehicle_api::facing(0.0, 0.0);
    let to = vehicle_api::facing(0.0, 180.0);
    let half = vehicle_api::turned_towards(from, to, 90.0);
    let off = (apart(from, half) - 90.0).abs();
    check(
        worst < 0.01 && off < 0.01,
        format!("the steps are at most {worst:.4} degrees off, and a turn by 90 degrees {off:.4}"),
    )
}

const CITADEL: &str = "kjk.space:vehicle/citadel_station";

/// Three raiders attack a ship of the player, which stands still 1.6 km from the middle of Citadel
/// Station. The turrets of the station above and below it fire at them, and after half a minute the
/// raiders have lost much of their hulls and not only their shields.
fn station_hits_raiders() -> Result<String, String> {
    let mut records = vehicle_builtin::records()?;
    records.add(space_kotor::records(vfs::Game::Kotor2)?)?;
    let mut drive = Drive::on_foot(BoxWorld::new(), checked(&records)?, true)?;
    let still = (0.0, [0.0; 3]);
    let of_party = |craft: &mut sim_world::craft::CraftState| {
        craft.pilot = Some(CraftPilot {
            party: true,
            ..CraftPilot::new(InternId::of(REGULAR), factions::FRIENDLY_1)
        });
    };
    let station = put_as(&mut drive, CITADEL, [-1_600.0, 0.0, 0.0], still, of_party)?;
    put_as(&mut drive, COURIER, [0.0; 3], still, |craft| {
        of_party(craft);
        // It is there as long as the check goes on.
        let systems = craft.systems.iter_mut();
        systems.for_each(|own| own.hull = 1_000_000);
    })?;
    let mut raiders = Vec::new();
    for side in [-80.0, 0.0, 80.0] {
        let at = [-400.0, side, 60.0];
        raiders.push(put_as(&mut drive, COURIER, at, still, |craft| {
            craft.pilot = Some(CraftPilot::new(InternId::of(REGULAR), factions::HOSTILE_1));
        })?);
    }
    let hulls = |drive: &mut Drive| -> Vec<i32> {
        let mut hull = |id: &SimId| Some(drive.universe.craft(*id)?.systems?.hull);
        raiders.iter().map(|id| hull(id).unwrap_or(0)).collect()
    };
    let whole: i32 = hulls(&mut drive).iter().sum();
    let mut fired: BTreeMap<u8, usize> = BTreeMap::new();
    for _ in 0..30 * TICKS_A_SECOND {
        drive.step(Command::default(), None);
        let now = drive.snapshot()?;
        let fresh = |shot: &&CraftShot| shot.shooter == station && shot.start_ms == now.time_ms;
        for shot in now.shots.iter().filter(fresh) {
            *fired.entry(shot.gun).or_default() += 1;
        }
    }
    let left = hulls(&mut drive);
    let lost = whole - left.iter().sum::<i32>();
    check(
        lost * 6 > whole && fired.len() == 4,
        format!(
            "the turrets fired {:?} shots in 30 s. The hulls of the raiders lost {lost} of {whole} points and have {left:?} left",
            fired.values().collect::<Vec<_>>()
        ),
    )
}

pub fn probes() -> Checks {
    vec![
        (
            "the turrets of Citadel Station hit raiders",
            station_hits_raiders(),
        ),
        ("the steps of a turret's direction", keeps_directions()),
        ("a turret follows the player's view", follows_view()),
        ("a turret stays in its arc", stays_in_arc()),
        ("a turret has places for two guns", guns_on_a_turret()),
        ("a turret and its pieces", pieces_of_a_turret()),
        ("the crew fires the turrets", crew_defends()),
        (
            "the crew fires at the part that the pilot aims at",
            crew_aims_at_a_part(),
        ),
        ("a player has a turret alone", player_keeps_turret()),
        ("the ship's own pilot takes over", takes_over()),
        (
            "the ship's own pilot flies while the player walks about",
            flies_alone(),
        ),
        ("a vehicle leaves without its driver", goes_away()),
        ("a vehicle of a mod that leaves", is_forgotten()),
        (
            "a mod chooses what a vehicle does without its pilot",
            chosen_by_a_mod(),
        ),
        ("a saved fight with gunners goes on", goes_on()),
        ("a script chooses another gunner", another_gunner()),
    ]
}
