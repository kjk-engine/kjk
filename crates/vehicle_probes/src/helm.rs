//! Checks of the helm: a ship flies by order and not by stick, and the captain of an AI
//! ship gives the same orders.

use sim::action::{Action, HelmOrder, HelmSide};
use sim::moves::view_angles;
use sim::notice::Notice;
use sim::probe::{Checks, check};
use sim::{Command, StepReason, TickInput, Universe, UniverseHead, UniverseLoadPolicy, buttons};
use sim_core::math::{Vec3, dot};
use sim_core::{InternId, SimId};
use sim_world::combat::sheet::factions;
use sim_world::craft::{Course, CraftPilot, Helm, RigidState};
use vehicle_api::{VehicleCatalog, apart, turned};

use crate::guns::{Fight, STATION, put_as};
use crate::parts::change_of;
use crate::{COURIER, Drive, PLAYER, TICK_MS, TICKS_A_SECOND, length, vehicles};

pub(crate) const FRIGATE: &str = "kjk.vehicles:vehicle/frigate";
const CAPTAIN: &str = "kjk.vehicles:pilot/captain";

/// The seats of the frigate.
pub(crate) const BRIDGE: u8 = 0;
const HELM: u8 = 1;
const ENGINEER: u8 = 5;

/// How far away the ships of these checks stay from others.
const FAR_M: u16 = 3_000;

/// The share of the distance by which a ship may be off.
const OFF: f32 = 0.1;

/// The side points at the target as long as it is within this angle. A side has a quarter
/// of the ship.
const SIDE_DEG: f32 = 45.0;

/// The player in the seat `seat` of the ship `vehicle` in open space.
pub(crate) fn aboard(vehicle: &str, seat: u8) -> Result<Fight, String> {
    aboard_with(vehicles()?, vehicle, seat)
}

/// The same with the vehicles of `catalog`.
pub(crate) fn aboard_with(
    catalog: VehicleCatalog,
    vehicle: &str,
    seat: u8,
) -> Result<Fight, String> {
    let drive = Drive::on_foot(collision::BoxWorld::new(), catalog, true)?;
    aboard_in(drive, vehicle, seat)
}

/// The same for a player who is alone in a level already.
pub(crate) fn aboard_in(mut drive: Drive, vehicle: &str, seat: u8) -> Result<Fight, String> {
    let soles = crate::soles(&drive.character()?);
    let at = (drive.catalog().vehicle(InternId::of(vehicle)))
        .ok_or("there is no such ship")?
        .seats[usize::from(seat)]
    .record
    .at;
    let at = [soles[0] - at[0], soles[1] - at[1], soles[2] - at[2] + 0.6];
    drive.craft = put_as(&mut drive, vehicle, at, (0.0, [0.0; 3]), |_| {})?;
    let mut fight = Fight { drive };
    fight.drive.enter(seat);
    fight.drive.seated(seat)?;
    Ok(fight)
}

/// A ship that nobody is in. It flies straight on by itself with `share` of its top speed.
fn passes_by(
    fight: &mut Fight,
    vehicle: &str,
    at: Vec3,
    yaw: f32,
    share: f32,
) -> Result<SimId, String> {
    let middle = fight.middle()?;
    let at = std::array::from_fn(|axis| middle[axis] + at[axis]);
    put_as(&mut fight.drive, vehicle, at, (yaw, [0.0; 3]), |craft| {
        craft.helm = Some(Helm {
            course: Course::Heading(turned([yaw, 0.0, 0.0])),
            speed: (share * 255.0) as u8,
            is_let_go: false,
        });
    })
}

fn act(fight: &mut Fight, order: HelmOrder) {
    let action = Action::OrderHelm(order);
    fight.drive.step(Command::default(), Some(action));
}

fn helm(fight: &mut Fight, craft: SimId) -> Result<Option<Helm>, String> {
    let state = fight.drive.universe.craft(craft).ok_or("a ship is gone")?;
    Ok(state.helm)
}

fn body(fight: &mut Fight, craft: SimId) -> Result<RigidState, String> {
    let state = fight.drive.universe.craft(craft);
    let body = state.and_then(|craft| craft.body);
    Ok(body.ok_or("a ship is gone")?.body)
}

/// Which way a side of a ship points, along its own axes.
fn points(side: HelmSide) -> Vec3 {
    match side {
        HelmSide::Front => [1.0, 0.0, 0.0],
        HelmSide::Left => [0.0, 1.0, 0.0],
        HelmSide::Right => [0.0, -1.0, 0.0],
        HelmSide::Rear => [-1.0, 0.0, 0.0],
    }
}

/// How far `other` is from `own` in metres, and how many degrees the side of `own` points
/// past it.
fn seen(own: &RigidState, other: &RigidState, side: HelmSide) -> (f32, f32) {
    let way = other.pos.minus(own.pos);
    (length(way), apart(own.rot.turn_f32(points(side)), way))
}

/// How well a ship kept its distance and its side for some time.
#[derive(Debug, Default)]
struct Kept {
    /// How long it took to get there, in seconds.
    after_s: f32,
    nearest: f32,
    furthest: f32,
    /// The most that the side pointed past the other ship, in degrees.
    past_deg: f32,
    /// How far the ship flew meanwhile, in metres.
    flown: f32,
}

impl Kept {
    fn is_good(&self, far_m: f32) -> bool {
        self.nearest >= far_m * (1.0 - OFF)
            && self.furthest <= far_m * (1.0 + OFF)
            && self.past_deg <= SIDE_DEG
    }

    fn tell(&self) -> String {
        format!(
            "after {:.0} s it was there, and then it stayed {:.0} to {:.0} m away with the side at most {:.0} degrees off, while it flew {:.0} m",
            self.after_s, self.nearest, self.furthest, self.past_deg, self.flown
        )
    }
}

/// Waits until `own` is at its distance from `other`, and then watches it for `watch_s`.
/// `tick` runs in every tick.
fn watch(
    fight: &mut Fight,
    (own, other, side): (SimId, SimId, HelmSide),
    (far_m, most_s, watch_s): (f32, f32, f32),
    mut tick: impl FnMut(&mut Fight) -> Result<(), String>,
) -> Result<Kept, String> {
    let mut kept = Kept {
        nearest: f32::MAX,
        ..Kept::default()
    };
    let mut step = |fight: &mut Fight| -> Result<(RigidState, f32, f32), String> {
        tick(fight)?;
        fight.drive.step(Command::default(), None);
        let (own, other) = (body(fight, own)?, body(fight, other)?);
        let (far, past) = seen(&own, &other, side);
        Ok((own, far, past))
    };
    // It is there when it was there for five seconds without a break.
    let mut since = 0.0;
    while since < 5.0 {
        let (_, far, past) = step(fight)?;
        let is_there = (far / far_m - 1.0).abs() <= OFF && past <= SIDE_DEG;
        let tick_s = TICK_MS as f32 / 1_000.0;
        since = if is_there { since + tick_s } else { 0.0 };
        kept.after_s += tick_s;
        if kept.after_s > most_s {
            return Err(format!(
                "after {most_s:.0} s it was still {far:.0} m away with the side {past:.0} degrees off"
            ));
        }
    }
    for _ in 0..(watch_s * TICKS_A_SECOND as f32) as u64 {
        let (own, far, past) = step(fight)?;
        kept.nearest = kept.nearest.min(far);
        kept.furthest = kept.furthest.max(far);
        kept.past_deg = kept.past_deg.max(past);
        kept.flown += length(own.vel) * TICK_MS as f32 / 1_000.0;
    }
    Ok(kept)
}

/// A player on the bridge of a frigate orders it to keep its left side to a courier that
/// flies by, 3 km away.
fn keeps_its_side() -> Result<String, String> {
    let mut fight = aboard(FRIGATE, HELM)?;
    let own = fight.drive.craft;
    let other = passes_by(&mut fight, COURIER, [7_000.0, 2_000.0, 600.0], 70.0, 0.2)?;
    fight.wait(1.0);
    act(
        &mut fight,
        HelmOrder::Keep {
            to: Some(other),
            side: HelmSide::Left,
            far_m: FAR_M,
            speed: 130,
        },
    );
    let told = fight.drive.notices();
    let ships = (own, other, HelmSide::Left);
    let kept = watch(&mut fight, ships, (f32::from(FAR_M), 300.0, 180.0), |_| {
        Ok(())
    })?;
    let speed = length(body(&mut fight, other)?.vel);
    check(
        kept.is_good(f32::from(FAR_M)) && kept.flown > 1_000.0 && told.is_empty(),
        format!("the courier flew at {speed:.0} m/s. {}", kept.tell()),
    )
}

/// An AI captain attacks the player's frigate, which keeps its own right side to it. Both
/// circle around each other, and the heavy turrets of both fire.
fn captains_fight() -> Result<String, String> {
    let mut fight = aboard(FRIGATE, HELM)?;
    let own = fight.drive.craft;
    let middle = fight.middle()?;
    let at = [middle[0] + 7_500.0, middle[1] - 1_500.0, middle[2] - 400.0];
    let foe = put_as(&mut fight.drive, FRIGATE, at, (120.0, [0.0; 3]), |craft| {
        craft.pilot = Some(CraftPilot::new(InternId::of(CAPTAIN), factions::HOSTILE_1));
    })?;
    fight.wait(1.0);
    act(
        &mut fight,
        HelmOrder::Keep {
            to: None,
            side: HelmSide::Right,
            far_m: FAR_M,
            speed: 60,
        },
    );
    let ordered = helm(&mut fight, own)?.and_then(|helm| helm.target());
    // Which side the captain has chosen.
    let pilot = fight.drive.universe.craft(foe).and_then(|own| own.pilot);
    let mode = pilot.ok_or("the enemy has no captain")?.mode;
    let side = (mode.checked_sub(2)).and_then(|nth| HelmSide::ALL.get(usize::from(nth)));
    let side = *side.ok_or("the captain does nothing")?;
    let mut fired = [0_u32; 2];
    let kept = watch(
        &mut fight,
        (foe, own, side),
        (f32::from(FAR_M), 300.0, 120.0),
        |fight| {
            let now = fight.drive.snapshot()?;
            for shot in now.shots.iter().filter(|shot| shot.start_ms == now.time_ms) {
                fired[usize::from(shot.shooter == foe)] += 1;
            }
            Ok(())
        },
    )?;
    let whole = 30_000;
    let hulls = [fight.hull(own)?, fight.hull(foe)?];
    let hurt = |ship: &sim_world::craft::CraftSystems| {
        (ship.parts.iter()).any(|part| part.integrity < 1_000)
            || ship.hull < whole
            || ship.shields.iter().any(|points| *points < 2_500)
    };
    let both = [fight.systems(own)?, fight.systems(foe)?];
    check(
        ordered == Some(foe)
            && kept.is_good(f32::from(FAR_M))
            && fired.iter().all(|shots| *shots > 60)
            && both.iter().all(hurt),
        format!(
            "the captain keeps the {side:?} side to the player: {}. The ships fired {fired:?} shots, and the hulls have {hulls:?} points left",
            kept.tell()
        ),
    )
}

/// Every side of a ship can be kept to something that stands still, from too close and from
/// too far away.
fn has_four_sides() -> Result<String, String> {
    let mut told = Vec::new();
    let mut is_good = true;
    for (side, start_m) in [
        (HelmSide::Front, 2_500.0),
        (HelmSide::Rear, 400.0),
        (HelmSide::Left, 400.0),
        (HelmSide::Right, 2_500.0),
    ] {
        let mut fight = Fight::new()?;
        let own = fight.drive.craft;
        let station = fight.target(STATION, [start_m, 100.0, -80.0], 0.0, [0.0; 3])?;
        fight.wait(1.0);
        act(
            &mut fight,
            HelmOrder::Keep {
                to: None,
                side,
                far_m: 1_000,
                speed: 0,
            },
        );
        let ships = (own, station, side);
        let kept = watch(&mut fight, ships, (1_000.0, 120.0, 30.0), |_| Ok(()))?;
        let speed = length(body(&mut fight, own)?.vel);
        is_good &= kept.is_good(1_000.0) && speed < 3.0;
        told.push(format!(
            "{side:?} after {:.0} s, {:.0} to {:.0} m away and {:.0} degrees off",
            kept.after_s, kept.nearest, kept.furthest, kept.past_deg
        ));
    }
    check(is_good, told.join(", "))
}

/// The ship turns to where the player looks and flies on. The order holds while the player
/// still pushes the stick as before, and it ends when the player pushes it again.
fn ends_by_hand() -> Result<String, String> {
    let mut fight = Fight::new()?;
    let own = fight.drive.craft;
    let looks = Command {
        angles: view_angles(-20.0, 65.0),
        ..Command::default()
    };
    let pushes = Command {
        forward: 127,
        ..looks
    };
    let order = Action::OrderHelm(HelmOrder::Course { speed: 128 });
    fight.drive.step(pushes, Some(order));
    fight.drive.run(pushes, 1.0);
    let holds = helm(&mut fight, own)?.is_some();
    fight.drive.run(Command::default(), 14.0);
    let ship = body(&mut fight, own)?;
    let wanted = turned([65.0, 20.0, 0.0]).turn_f32([1.0, 0.0, 0.0]);
    let nose = apart(ship.rot.turn_f32([1.0, 0.0, 0.0]), wanted);
    let speed = length(ship.vel);
    let way = apart(ship.vel, wanted);
    fight.drive.run(pushes, 0.1);
    let ends = helm(&mut fight, own)?.is_none();
    fight.drive.run(pushes, 5.0);
    let after = length(body(&mut fight, own)?.vel);
    check(
        holds && nose < 1.0 && way < 1.0 && (speed - 90.0).abs() < 2.0 && ends && after > 170.0,
        format!(
            "the nose is {nose:.2} degrees and the flight {way:.2} degrees from where the player looked, at {speed:.0} m/s. The order held while the stick was still pushed: {holds}. It ended when the player pushed it again: {ends}, and the ship had {after:.0} m/s then"
        ),
    )
}

/// The ship goes on with the order while nobody steers. Only the seats of the bridge can
/// give one, and an order about a ship that is gone ends.
fn goes_on_alone() -> Result<String, String> {
    let mut fight = aboard(FRIGATE, BRIDGE)?;
    let own = fight.drive.craft;
    let other = passes_by(&mut fight, COURIER, [2_500.0, 0.0, 0.0], 90.0, 0.1)?;
    fight.wait(1.0);
    let keep = |to: SimId| HelmOrder::Keep {
        to: Some(to),
        side: HelmSide::Left,
        far_m: 2_000,
        speed: 200,
    };
    act(&mut fight, keep(other));
    fight.drive.enter(ENGINEER);
    fight.drive.seated(ENGINEER)?;
    let before = body(&mut fight, own)?.pos;
    fight.wait(20.0);
    let flown = length(body(&mut fight, own)?.pos.minus(before));
    let still = helm(&mut fight, own)?.is_some();
    let _ = fight.drive.notices();
    act(&mut fight, HelmOrder::End);
    let refused = fight.drive.notices();
    let kept = helm(&mut fight, own)?.is_some();
    change_of(&mut fight, other, |systems| systems.hull = 0)?;
    fight.wait(0.2);
    let ended = helm(&mut fight, own)?.is_none();
    check(
        flown > 200.0 && still && refused == [Notice::CannotUse] && kept && ended,
        format!(
            "the ship flew {flown:.0} m while its captain sat in another seat. The engineer's order was refused: {refused:?}. The order ended with the other ship: {ended}"
        ),
    )
}

/// A frigate on its course flies around a station that is in its way.
fn gets_past() -> Result<String, String> {
    let mut fight = aboard(FRIGATE, HELM)?;
    let own = fight.drive.craft;
    let station = fight.target(STATION, [2_500.0, 5.0, 3.0], 0.0, [0.0; 3])?;
    act(&mut fight, HelmOrder::Course { speed: 255 });
    let mut closest = f32::MAX;
    for _ in 0..60 * TICKS_A_SECOND {
        fight.drive.step(Command::default(), None);
        let way = body(&mut fight, own)?
            .pos
            .minus(body(&mut fight, station)?.pos);
        closest = closest.min(length(way));
    }
    let ship = body(&mut fight, own)?;
    let past = body(&mut fight, station)?.pos.minus(ship.pos)[0] < 0.0;
    let nose = apart(ship.rot.turn_f32([1.0, 0.0, 0.0]), [1.0, 0.0, 0.0]);
    let whole = fight.hull(own)?;
    check(
        past && closest > 100.0 && nose < 3.0 && whole == 30_000,
        format!(
            "the frigate came as close as {closest:.0} m, is past the station: {past}, and its nose is {nose:.1} degrees off its course again"
        ),
    )
}

/// A saved game goes on in the same way while two ships carry out orders.
fn goes_on_after_a_load() -> Result<String, String> {
    let mut fight = aboard(FRIGATE, HELM)?;
    let other = passes_by(&mut fight, COURIER, [3_500.0, 500.0, 0.0], 60.0, 0.3)?;
    fight.wait(1.0);
    act(
        &mut fight,
        HelmOrder::Keep {
            to: Some(other),
            side: HelmSide::Right,
            far_m: 2_500,
            speed: 100,
        },
    );
    fight.wait(5.0);
    let level = fight.drive.level.clone();
    let head = fight.drive.universe.to_head().encode();
    let head = UniverseHead::decode(&head).map_err(|error| error.to_string())?;
    let mut saved = Universe::from_head(&head, |_| level.clone(), UniverseLoadPolicy::default())
        .map_err(|error| error.to_string())?
        .universe;
    let mut input = TickInput::default();
    input.insert(PLAYER, Command::default());
    let mut same = 0;
    for _ in 0..6 * TICKS_A_SECOND {
        let own = fight.drive.step(Command::default(), None);
        let step = saved.step(fight.drive.tick, &input, TICK_MS, StepReason::Authority);
        if step.universe_hash() != own.universe_hash() {
            return Err(format!("the two games differ after {same} ticks"));
        }
        same += 1;
    }
    Ok(format!("the same for {same} ticks"))
}

/// The player at the helm still fires while the ship flies by itself.
fn helm_leaves_the_hands_free() -> Result<String, String> {
    let mut fight = Fight::new()?;
    let own = fight.drive.craft;
    act(&mut fight, HelmOrder::Course { speed: 128 });
    let fires = Command {
        buttons: buttons::ATTACK,
        ..Command::default()
    };
    let mut shots = 0;
    for _ in 0..2 * TICKS_A_SECOND {
        fight.drive.step(fires, None);
        let now = fight.drive.snapshot()?;
        shots += (now.shots.iter())
            .filter(|shot| shot.start_ms == now.time_ms)
            .count();
    }
    let ship = body(&mut fight, own)?;
    let speed = dot(ship.vel, ship.rot.turn_f32([1.0, 0.0, 0.0]));
    check(
        shots >= 10 && speed > 50.0 && helm(&mut fight, own)?.is_some(),
        format!("{shots} shots in 2 s, and the ship flew at {speed:.0} m/s by itself"),
    )
}

pub fn probes() -> Checks {
    vec![
        (
            "a capital ship keeps its side to a target at 3 km",
            keeps_its_side(),
        ),
        ("two capital ships fight side to side", captains_fight()),
        ("a ship can keep each of its sides", has_four_sides()),
        ("steering by hand ends the order", ends_by_hand()),
        ("the order goes on without a pilot", goes_on_alone()),
        ("a ship on its course gets past a station", gets_past()),
        ("the pilot has the hands free", helm_leaves_the_hands_free()),
        ("a loaded game flies the same way", goes_on_after_a_load()),
    ]
}
