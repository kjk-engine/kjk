//! Ships that the sensors of a player have not found are not sent to this player, so a changed
//! client cannot show them (`sim::interest::AddedInterest::by_sensors`). These checks look at what
//! leaves the host, at when a ship comes into sight, at what the player's own computer works out
//! ahead of the host, and at what it costs a host with many players.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;

use collision::BoxWorld;
use net::session::probes::conditions;
use sim::action::Action;
use sim::interest::AddedInterest;
use sim::probe::{Checks, check};
use sim::{CraftPos, Level, Seat, Snapshot, TickInput, Universe, Unknown};
use sim_core::{InternId, SimId};
use sim_world::combat::sheet::factions;
use sim_world::craft::{CraftMissile, CraftPilot, CraftShot, CraftState, Order, RigidState, Wing};
use universe_host::probes::player::Player;
use universe_host::probes::rig::{Begun, Rig, change_world};
use vehicle_api::VehicleCatalog;

use crate::boarding::stand_at;
use crate::docks::level_of;
use crate::far_ships::{OneSystem, secrets, snapshots};
use crate::guns::{WHOLE, put, put_as};
use crate::squadron::board;
use crate::{CELL as SPACE, COURIER, Drive, TICKS_A_SECOND, ahead, soles, vehicles, with_a_mod};

const DROID: &str = "kjk.vehicles:vehicle/scout_droid";
const REGULAR: &str = "kjk.vehicles:pilot/regular";
const HEAVY_LASER: &str = "kjk.vehicles:shot/heavy_laser";
/// The sensors of a courier find another courier from 8 km away.
const FAR_M: f32 = 12_000.0;
/// How fast a shot of a heavy laser is, in metres per second.
const SHOT_M_S: f32 = 900.0;

/// Couriers without sensors. Their players know another ship only when it is in sight.
const BLIND: &str = r#"
schema = 1

[[records]]
record = "kjk.vehicles:vehicle/courier"
[records.fields]
sensors_m = 0.0
"#;

fn by_sensors(by_sensors: bool) -> AddedInterest {
    AddedInterest {
        by_sensors,
        ..AddedInterest::default()
    }
}

/// Open space with the vehicles of `catalog`, for so many players.
fn space(catalog: VehicleCatalog, players: u8) -> Result<(Drive, Level), String> {
    let space = level_of("void", BoxWorld::new(), &Arc::new(catalog));
    let mut drive = Drive::with_seats(space.clone(), true, players)?;
    drive.universe.set_portals_wait(true);
    Ok((drive, space))
}

fn place_of(universe: &mut Universe, ship: SimId) -> Result<[f32; 3], String> {
    let body = universe.craft(ship).and_then(|craft| craft.body);
    Ok(body.ok_or("a ship is gone")?.body.pos.metres_f32())
}

/// Puts the ship `ship` at `at` with the velocity `vel`.
fn put_at(universe: &mut Universe, ship: SimId, at: [f32; 3], vel: [f32; 3]) -> Result<(), String> {
    let pos = CraftPos::from_metres(at.map(f64::from)).ok_or("the place is out of reach")?;
    let cell = universe.cell_mut(SPACE).ok_or("no cell")?;
    cell.sim_mut().change_craft(ship, |craft| {
        if let Some(body) = &mut craft.body {
            (body.body.pos, body.body.vel) = (pos, vel);
        }
    });
    Ok(())
}

/// A shot that `shooter` fires now, `at` a place and with the velocity `vel`.
fn shot_of(shooter: SimId, at: [f32; 3], vel: [f32; 3], now_ms: u64) -> CraftShot {
    CraftShot {
        kind: InternId::of(HEAVY_LASER),
        shooter,
        gun: 0,
        gunner: None,
        from: CraftPos::from_metres(at.map(f64::from)).unwrap_or(CraftPos::ORIGIN),
        vel,
        start_ms: now_ms,
        lag_ms: 0,
        count: 1,
    }
}

fn fire(universe: &mut Universe, shooter: SimId, at: [f32; 3], vel: [f32; 3]) {
    change_world(universe, SPACE, |snapshot| {
        let shot = shot_of(shooter, at, vel, snapshot.time_ms);
        snapshot.shots.push(shot);
    });
}

fn has(world: &Snapshot, ship: SimId) -> bool {
    (world.crafts.binary_search_by_key(&ship, |(id, _)| *id)).is_ok()
}

/// The newest snapshot that the first player without the game's client has.
fn newest(rig: &Rig) -> Option<&Arc<Snapshot>> {
    let had = rig.guests[0].client.cells.cells.get(&SPACE)?;
    Some(&had.ring.newest()?.snapshot)
}

/// The second player flies far away from the first one. The host leaves out the second player's
/// ship, the player in it, its shots that are out of sight and its missiles. The numbers that
/// change when a ship is made or a pilot rolls dice are always the same.
fn left_out() -> Result<String, String> {
    let (mut drive, _) = space(vehicles()?, 2)?;
    let own = board(&mut drive, Seat(0), 0.0)?;
    let far = board(&mut drive, Seat(1), 180.0)?;
    let middle = place_of(&mut drive.universe, own)?;
    let beside = |metres: f32| [middle[0], middle[1] + metres, middle[2]];
    put_at(&mut drive.universe, far, beside(FAR_M), [0.0; 3])?;
    // The sensors forget the ship that was beside the own one.
    for _ in 0..12 * TICKS_A_SECOND {
        drive.tick(&TickInput::default());
    }
    let now = snapshots(&mut drive.universe);
    let there = now.get(&SPACE).ok_or("the cell is not active")?;
    let pilot = there.body(Seat(1)).ok_or("the second player is gone")?.id;
    let hides = |change: &dyn Fn(&mut Snapshot)| {
        let mut now = now.clone();
        let there = Arc::make_mut(now.get_mut(&SPACE).expect("it is active"));
        change(there);
        let [hidden, _] = secrets(&drive.universe, &now, (Seat(0), true));
        hidden
    };
    let shoots = |metres: f32| {
        let at = beside(metres);
        move |there: &mut Snapshot| {
            let shot = shot_of(far, at, [0.0, SHOT_M_S, 0.0], there.time_ms);
            there.shots.push(shot);
        }
    };
    let whom = [
        hides(&|_| {}),
        hides(&shoots(FAR_M)),
        hides(&shoots(2_000.0)),
    ];
    let mut both = vec![far, pilot];
    both.sort_unstable();
    let is_table = whom == [both.clone(), both.clone(), vec![]];

    // What is left of the snapshot. The one of a world in which more has happened has to look the
    // same.
    let mut fires = Snapshot::clone(there);
    shoots(FAR_M)(&mut fires);
    let jammer = InternId::of("jammer");
    let missile_at = |target: Option<SimId>| CraftState {
        missile: Some(CraftMissile {
            shooter: own,
            gun: 0,
            gunner: None,
            target,
            part: target.map(|_| jammer),
            start_ms: there.time_ms,
        }),
        ..CraftState::default()
    };
    fires.crafts.push((SimId(u32::MAX - 1), missile_at(None)));
    // In the other world the hidden ship is somewhere else and is hit, and the pilot turns. The own
    // ship and its missile aim at a part of the hidden one.
    let mut more = fires.clone();
    let _ = (more.ids.take(), more.authority.next_u32());
    if let Some((_, missile)) = more.crafts.last_mut() {
        *missile = missile_at(Some(far));
    }
    for (_, ship) in more.crafts.iter_mut().filter(|(id, _)| *id == own) {
        for seat in ship.seats.iter_mut().flat_map(|seats| &mut seats.0) {
            (seat.lock, seat.lock_ms, seat.part) = (Some(far), 700, Some(jammer));
        }
    }
    let at = more.crafts.binary_search_by_key(&far, |(id, _)| *id);
    let craft = &mut more.crafts[at.map_err(|_| "the ship is gone")?].1;
    if let Some(body) = &mut craft.body {
        let there = beside(FAR_M + 700.0).map(f64::from);
        body.body.pos = CraftPos::from_metres(there).ok_or("the place is out of reach")?;
        body.body.vel = [120.0, -30.0, 5.0];
    }
    if let Some(systems) = &mut craft.systems {
        systems.hull -= 100;
    }
    let sits = more.entities.iter_mut().find(|entity| entity.id == pilot);
    sits.ok_or("the pilot is gone")?.position[0] += 40.0;
    more.shots.push(shot_of(
        far,
        beside(FAR_M + 90.0),
        [0.0, SHOT_M_S, 0.0],
        there.time_ms,
    ));
    let hidden: BTreeSet<SimId> = both.iter().copied().collect();
    let none = BTreeSet::new();
    let unknown = Unknown {
        hidden: &hidden,
        sealed: &none,
        by_sensors: true,
    };
    let told = |world: &Snapshot| {
        let (whole, told) = (world.split(), world.without(unknown, None)?);
        let mut bytes = [told.head(&whole), told.tail.clone(), told.shots.clone()].concat();
        for row in &told.crafts {
            bytes.extend([&row.hot[..], &row.cold[..]].concat());
        }
        for part in told.tail_cold(&whole) {
            bytes.extend_from_slice(&part);
        }
        Some((bytes, told.flying.len(), told.crafts.len()))
    };
    let (one, other) = (told(&fires), told(&more));
    let counts = one.as_ref().map(|(_, shots, crafts)| (*shots, *crafts));
    check(
        is_table && one == other && counts == Some((0, 3)),
        format!(
            "Whom the player may not know of, when the far ship does nothing, fires out of sight and fires in sight: {whom:?}. What the player is told has {counts:?} shots and crafts with everybody in their seats. It is the same when the far ship is somewhere else, was hit and fired once more, its pilot moved, a missile and the own ship aim at a part of it, and the host made a ship and rolled the dice: {}",
            one == other
        ),
    )
}

/// A ship that is far away fires at the player. It is not sent until the shot comes into sight.
/// Then the player gets the ship and the shot in time to see the shot come. When nothing of the
/// ship is in sight any more, it goes away again. Later it flies into the reach of the sensors.
fn comes_into_sight() -> Result<String, String> {
    let (mut drive, space) = space(vehicles()?, 1)?;
    let own = board(&mut drive, Seat(0), 0.0)?;
    let middle = place_of(&mut drive.universe, own)?;
    let beside = |metres: f32| [middle[0] + 60.0, middle[1] + metres, middle[2]];
    let far = put_as(&mut drive, COURIER, beside(FAR_M), (0.0, [0.0; 3]), |_| {})?;
    let mut rig = Rig::begin(Begun {
        seats: 1,
        link: conditions(40, 5, 1, 1),
        universe: drive.universe,
        levels: [(SPACE, space)].into(),
        cells: Box::new(OneSystem),
        added: by_sensors(true),
    });
    // The rig looks for the number of the ship in everything that the player has.
    rig.join();
    rig.guests[0].seen.hidden = [far].into();
    rig.gather(0);
    rig.run(2.0);
    let knows = |rig: &Rig| newest(rig).is_some_and(|world| has(world, far));
    // Out of sight.
    rig.change(|universe| fire(universe, far, beside(FAR_M), [0.0, SHOT_M_S, 0.0]));
    rig.run(1.0);
    let is_secret = !knows(&rig) && newest(&rig).is_some_and(|world| world.shots.is_empty());
    // On its way to a place 60 m beside the player's ship.
    rig.guests[0].seen.hidden.clear();
    rig.change(|universe| fire(universe, far, beside(4_000.0), [0.0, -SHOT_M_S, 0.0]));
    let shows = |rig: &Rig| {
        let world = newest(rig)?;
        // The shot that was fired out of sight is still on its way too.
        let ways = world.shots.iter().filter_map(|shot| shot.at(world.time_ms));
        let ways = ways.map(|at| at.metres_f32()[1] - middle[1]);
        let nearest = ways.min_by(|a, b| a.abs().total_cmp(&b.abs()))?;
        has(world, far).then_some(nearest)
    };
    let after = rig.until(6.0, |rig| shows(rig).is_some());
    let shown_m = shows(&rig);
    // The shot flies for 5 seconds.
    let gone = rig.until(12.0, |rig| !knows(rig));
    rig.run(0.5);
    let is_gone = !knows(&rig);
    // The sensors find a courier from 8 km away.
    rig.change(|universe| put_at(universe, far, beside(7_000.0), [0.0; 3]))?;
    let finds = |rig: &Rig| {
        let world = rig.world(SPACE);
        world.is_some_and(|world| world.contacts.between(own, far).is_some())
    };
    let found = rig.until(5.0, |rig| finds(rig));
    let comes = rig.until(1.0, |rig| knows(rig));
    let is_right = is_secret
        && shown_m.is_some_and(|metres| (1_000.0..2_400.0).contains(&metres))
        && gone.is_some()
        && is_gone
        && found.is_some()
        && comes.is_some_and(|seconds| seconds < 0.3);
    let judged = rig.judge();
    check(
        is_right && judged.is_right(),
        format!(
            "The player did not know of the ship nor of its shot out of sight: {is_secret}. The other shot was fired 4000 m away. The player had it and the ship after {after:?} s, when it was {shown_m:?} m away. The ship was gone again {gone:?} s later: {is_gone}. The sensors found it {found:?} s after it came nearer, and the player had it after another {comes:?} s. {judged}"
        ),
    )
}

/// What the game of a player worked out ahead of the host.
#[derive(Debug, Clone, Copy, Default)]
struct Ahead {
    /// How far the own ship was from the host's at most, in metres, and in how many ticks they
    /// were compared.
    off_m: f32,
    /// How long after the start of a round that was.
    off_at_s: f32,
    ticks: u32,
    corrections: u64,
    jumps: u64,
    mismatches: u64,
    /// Snapshots with another hash than the host's.
    check_failures: u64,
    /// How often the droid came into sight, and how often the ship ran into it.
    comes: u32,
    touches: u32,
    /// How often a shot hit the ship.
    hits: u32,
    /// How near its middle came to the middle of the ship, in metres.
    near_m: f32,
    /// Ticks in which it touched the ship and the player did not know it.
    unseen: u32,
}

/// The player flies into a droid again and again, and a ship 5 km away fires at the player just
/// before. The player's ship has no sensors, so the player knows the two only while they are in
/// sight.
fn meets(is_on: bool) -> Result<(Ahead, String), String> {
    const ROUNDS: u32 = 8;
    let (mut drive, space) = space(with_a_mod("blind", BLIND)?, 1)?;
    let own = board(&mut drive, Seat(0), 0.0)?;
    let middle = place_of(&mut drive.universe, own)?;
    let far = |metres: f32| [middle[0], middle[1] + metres, middle[2]];
    let droid = put_as(&mut drive, DROID, far(3_000.0), (0.0, [0.0; 3]), |_| {})?;
    let hunter = put_as(&mut drive, COURIER, far(-5_000.0), (0.0, [0.0; 3]), |_| {})?;
    let mut rig = Rig::begin(Begun {
        seats: 1,
        // Nothing is lost, so only what the player does not know can make a difference.
        link: conditions(60, 0, 0, 1),
        universe: drive.universe,
        levels: [(SPACE, space)].into(),
        cells: Box::new(OneSystem),
        added: by_sensors(is_on),
    });
    rig.gather_players(1, &Player::config());
    rig.players[0].steers = Some(ahead(1.0));
    rig.run(3.0);
    let mut ahead = Ahead {
        near_m: f32::MAX,
        ..Ahead::default()
    };
    let before = rig.players[0].client.stats().clone();
    let (mut first, mut knew) = (BTreeMap::new(), true);
    for _ in 0..ROUNDS {
        rig.change(|universe| -> Result<(), String> {
            let body = universe.craft(own).and_then(|craft| craft.body);
            let RigidState { pos, vel, .. } = body.ok_or("the ship is gone")?.body;
            let (at, speed) = (pos.metres_f32(), length(vel));
            if speed < 20.0 {
                return Err(format!("the ship flies with only {speed} m/s"));
            }
            // It gets there in 4 seconds.
            let on_its_way = std::array::from_fn(|axis| at[axis] + vel[axis] * 4.0);
            put_at(universe, droid, on_its_way, [0.0; 3])?;
            let from = [at[0], at[1] - 900.0, at[2]];
            fire(universe, hunter, from, [vel[0], vel[1] + SHOT_M_S, vel[2]]);
            Ok(())
        })?;
        let begun = rig.world(SPACE).map_or(0, |world| world.tick);
        let mut was: Option<(f32, i32)> = None;
        // The host does not keep the ticks from before the flight that ended the last round.
        first.clear();
        rig.until(6.0, |rig| {
            let player = &rig.players[0].client;
            if let Some(world) = player.predicted()
                && let Some(at) = place_in(world, own)
            {
                first.entry(world.tick).or_insert(at);
            }
            let knows = player.authority().is_some_and(|world| has(world, droid));
            ahead.comes += u32::from(knows && !knew);
            knew = knows;
            let body = |ship: SimId| Some(craft_in(rig.world(SPACE)?, ship)?.body?.body);
            let hull = rig.world(SPACE).and_then(|world| {
                let systems = craft_in(world, own)?.systems.as_ref()?;
                Some(systems.hull)
            });
            if let Some(((own, other), hull)) = body(own).zip(body(droid)).zip(hull) {
                let apart = length(other.pos.minus(own.pos));
                ahead.near_m = ahead.near_m.min(apart);
                let speed = length(own.vel);
                let (faster, more) = was.unwrap_or((speed, hull));
                // Nothing else stops the ship so suddenly.
                let touches = faster - speed > 10.0 && apart < 15.0;
                ahead.touches += u32::from(touches);
                ahead.unseen += u32::from(touches && !knows);
                ahead.hits += u32::from(hull < more);
                was = Some((speed, hull));
            }
            while let Some((tick, _)) = first.first_key_value()
                && let Some(real) = rig.world_at(SPACE, *tick)
            {
                let (tick, guess) = first.pop_first().expect("it is there");
                if let Some(real) = place_in(real, own) {
                    let off = length(real.minus(guess));
                    if off > ahead.off_m {
                        let after = tick.saturating_sub(begun);
                        (ahead.off_m, ahead.off_at_s) = (off, after as f32 / TICKS_A_SECOND as f32);
                    }
                    ahead.ticks += 1;
                }
            }
            false
        });
        // Out of sight, for longer than the host remembers it, and until the ship has its full
        // speed again. A shot misses a ship that still speeds up.
        rig.change(|universe| put_at(universe, droid, far(3_000.0), [0.0; 3]))?;
        rig.run(10.0);
    }
    let after = rig.players[0].client.stats();
    ahead.corrections = after.corrections - before.corrections;
    ahead.jumps = after.snapped - before.snapped;
    ahead.mismatches = after.mismatches - before.mismatches;
    ahead.check_failures = after.check_failures - before.check_failures;
    let why = rig.players[0].mismatches();
    let judged = rig.judge();
    match judged.is_right() {
        true => Ok((
            ahead,
            format!("The own character was not as predicted at {why} looks. {judged}"),
        )),
        false => Err(format!("{ahead:?}. {judged}")),
    }
}

fn length(way: [f32; 3]) -> f32 {
    way.iter().map(|part| part * part).sum::<f32>().sqrt()
}

fn craft_in(world: &Snapshot, ship: SimId) -> Option<&CraftState> {
    let at = world.crafts.binary_search_by_key(&ship, |(id, _)| *id);
    Some(&world.crafts[at.ok()?].1)
}

fn place_in(world: &Snapshot, ship: SimId) -> Option<CraftPos> {
    Some(craft_in(world, ship)?.body.as_ref()?.body.pos)
}

/// The player's game works out the own ship as well as it does when the host sends everything.
fn ahead_of_the_host() -> Result<String, String> {
    let (all, before) = meets(false)?;
    let (found, judged) = meets(true)?;
    let is_right = found.ticks > 5_000
        && all.ticks > 5_000
        && found.touches == all.touches
        && found.touches >= 6
        && found.hits == all.hits
        && found.hits >= 6
        && found.comes >= 8
        && [found.unseen, all.unseen] == [0, 0]
        && found.check_failures == 0
        && found.corrections <= all.corrections
        && found.jumps <= all.jumps
        && found.mismatches <= all.mismatches
        && found.off_m <= all.off_m + 0.01;
    check(
        is_right,
        format!("With every ship: {all:?}. {before}. With the ships in sight: {found:?}. {judged}"),
    )
}

/// The pilot, the gunner of the same ship and a player whose ship flies in their squad see the
/// same ships. One ship is in the reach of the squad's other ship alone, and one is in nobody's
/// reach. A stranger beside the first ship does not see what only the squad knows.
fn crews_and_squads() -> Result<String, String> {
    const APART_M: f32 = 7_000.0;
    let (mut drive, _) = space(vehicles()?, 4)?;
    let own = board(&mut drive, Seat(0), 0.0)?;
    let body = drive.universe.craft(own).and_then(|craft| craft.body);
    let body = body.ok_or("a ship is gone")?;
    let catalog = Arc::clone(drive.level.vehicles());
    let courier = catalog.vehicle(body.class).ok_or("an unknown ship")?;
    let seat = courier.seats.get(1).ok_or("no second seat")?;
    let way = body.body.rot.turn_f32(seat.record.at);
    let at = body.body.pos.metres_f32();
    let at = std::array::from_fn(|axis| at[axis] + way[axis]);
    stand_at(&mut drive, Seat(1), (SPACE, at))?;
    let mut input = TickInput::default();
    let vehicle = own;
    input.act(Seat(1), Action::EnterSeat { vehicle, seat: 1 });
    drive.tick(&input);
    let mate = board(&mut drive, Seat(2), 0.0)?;
    let stranger = board(&mut drive, Seat(3), 0.0)?;
    let middle = place_of(&mut drive.universe, own)?;
    let beside = |metres: f32| [middle[0], middle[1] + metres, middle[2]];
    put_at(&mut drive.universe, mate, beside(APART_M), [0.0; 3])?;
    let at = [middle[0] - 300.0, middle[1], middle[2]];
    put_at(&mut drive.universe, stranger, at, [0.0; 3])?;
    let still = (0.0, [0.0; 3]);
    let shared = put_as(&mut drive, COURIER, beside(2.0 * APART_M), still, |_| {})?;
    let secret = put_as(&mut drive, COURIER, beside(-2.0 * APART_M), still, |_| {})?;
    for _ in 0..12 * TICKS_A_SECOND {
        drive.tick(&TickInput::default());
    }
    let mut now = snapshots(&mut drive.universe);
    let there = Arc::make_mut(now.get_mut(&SPACE).ok_or("the cell is not active")?);
    let sits = |seat| {
        let body = there.body(Seat(seat))?.id;
        Some(craft_in(there, body)?.attached?.parent)
    };
    let seats = [0, 1, 2, 3].map(sits);
    let at = there.crafts.binary_search_by_key(&mate, |(id, _)| *id);
    there.crafts[at.map_err(|_| "the ship is gone")?].1.pilot = Some(CraftPilot {
        wing: Some(Wing {
            leader: own,
            slot: 1,
            formation: InternId::NONE,
        }),
        ..CraftPilot::default()
    });
    let hidden = [0, 1, 2, 3].map(|seat| {
        let [hidden, _] = secrets(&drive.universe, &now, (Seat(seat), true));
        hidden
    });
    let mut both = vec![shared, secret];
    both.sort_unstable();
    let one = vec![secret];
    let is_right = seats == [own, own, mate, stranger].map(Some)
        && hidden == [one.clone(), one.clone(), one, both];
    check(
        is_right,
        format!(
            "The players sit in {seats:?}. {shared:?} is in the reach of the squad's other ship, and {secret:?} is in nobody's reach. Hidden from the pilot, the gunner, the player in the squad and the stranger: {hidden:?}"
        ),
    )
}

/// What a tick costs the host, in microseconds.
#[derive(Clone, Copy)]
struct Cost {
    interest_mean: f64,
    interest_slow: f64,
    encode_mean: f64,
    encode_slow: f64,
    /// How much a player is sent in a second.
    kb: f64,
}

impl fmt::Display for Cost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:.0} us in each tick to read who sees what and {:.0} us in the slowest hundredth, {:.0} us in each tick to write the packets and {:.0} us in the slowest jobs, and {:.1} KB/s for each player",
            self.interest_mean, self.interest_slow, self.encode_mean, self.encode_slow, self.kb
        )
    }
}

/// 64 players and 300 ships are in one piece of space. The host is measured while it sends every
/// ship, and while it sends the ships that the sensors have found. The clients of `WHOLE_CLIENTS`
/// players rebuild what they get, and the others only confirm it.
fn cost() -> Result<String, String> {
    const PLAYERS: u8 = 64;
    const SHIPS: usize = 300;
    const WIDE: usize = 18;
    const SECONDS: f64 = 4.0;
    const WHOLE_CLIENTS: u8 = 2;
    let (mut drive, space) = space(vehicles()?, PLAYERS)?;
    let snapshot = drive.snapshot()?;
    let state = snapshot.body(Seat(0)).and_then(|body| body.player);
    let middle = soles(&state.ok_or("a player is gone")?);
    let place = |nth: usize| {
        let [row, column] = [nth / WIDE, nth % WIDE].map(|at| (at as f32 - 8.5) * 2_000.0);
        [middle[0] + row, middle[1] + column, middle[2] + 300.0]
    };
    // The players' ships are spread over the whole field.
    let of_player = |seat: usize| seat * (SHIPS / usize::from(PLAYERS));
    let taken: BTreeSet<usize> = (0..usize::from(PLAYERS)).map(of_player).collect();
    for seat in 0..PLAYERS {
        let body = drive.snapshot()?;
        let state = body.body(Seat(seat)).and_then(|body| body.player);
        let from = soles(&state.ok_or("a player is gone")?);
        let at = [from[0] - 6.5, from[1] - 0.6, from[2] + 0.4];
        let vehicle = put(&mut drive, COURIER, at, (0.0, [0.0; 3]), (WHOLE, None))?;
        let mut input = TickInput::default();
        input.act(Seat(seat), Action::EnterSeat { vehicle, seat: 0 });
        drive.tick(&input);
        let to = place(of_player(usize::from(seat)));
        put_at(&mut drive.universe, vehicle, to, [40.0, 0.0, 0.0])?;
    }
    // The others fly side by side to places far away.
    for nth in (0..SHIPS).filter(|nth| !taken.contains(nth)) {
        let to = [place(nth)[0] + 80_000.0, place(nth)[1], place(nth)[2]];
        let to = CraftPos::from_metres(to.map(f64::from)).ok_or("the place is out of reach")?;
        let pilot = CraftPilot {
            party: true,
            order: Order::Hold(to),
            ..CraftPilot::new(InternId::of(REGULAR), factions::HOSTILE_1)
        };
        let way = (0.0, [100.0, 0.0, 0.0]);
        put_as(&mut drive, COURIER, place(nth), way, |craft| {
            craft.pilot = Some(pilot);
        })?;
    }
    for _ in 0..3 * TICKS_A_SECOND {
        drive.tick(&TickInput::default());
    }
    let now = snapshots(&mut drive.universe);
    let there = now.get(&SPACE).ok_or("the cell is not active")?;
    let flying = there.crafts.iter().filter(|(_, one)| one.body.is_some());
    let seated = there
        .crafts
        .iter()
        .filter(|(_, one)| one.attached.is_some());
    let (flying, seated) = (flying.count(), seated.count());
    let hidden = (0..PLAYERS).map(|seat| {
        let [hidden, _] = secrets(&drive.universe, &now, (Seat(seat), true));
        hidden.len()
    });
    let hidden = hidden.sum::<usize>() / usize::from(PLAYERS);

    let mut rig = Rig::begin(Begun {
        seats: PLAYERS,
        link: conditions(20, 2, 0, 1),
        universe: drive.universe,
        levels: [(SPACE, space)].into(),
        cells: Box::new(OneSystem),
        added: by_sensors(false),
    });
    rig.compares = false;
    for nth in 0..PLAYERS {
        let guest = rig.join();
        rig.guests[guest].client.cells.only_confirms = nth >= WHOLE_CLIENTS;
    }
    rig.gather(0);
    let mut measure = |is_on: bool| {
        rig.add_interest(by_sensors(is_on));
        rig.run(2.0);
        let bytes = |rig: &Rig| {
            let views = (0..PLAYERS).filter_map(|seat| rig.connection(seat));
            views.map(|view| view.link.bytes_sent).sum::<u64>()
        };
        let before = bytes(&rig);
        rig.took.clear();
        rig.jobs.clear();
        rig.run(SECONDS);
        let sent = (bytes(&rig) - before) as f64;
        let ticks = rig.took.len().max(1) as f64;
        let interest = rig.took.iter().map(|took| took.view_us as f64);
        let jobs = rig.jobs.iter().map(|(_, us)| *us);
        // The slowest hundredth part.
        let slow = |all: Vec<f64>| {
            let mut all = all;
            all.sort_by(f64::total_cmp);
            all.get(all.len() * 99 / 100).copied().unwrap_or(0.0)
        };
        Cost {
            interest_mean: interest.clone().sum::<f64>() / ticks,
            interest_slow: slow(interest.collect()),
            encode_mean: jobs.clone().sum::<f64>() / ticks,
            encode_slow: slow(jobs.collect()),
            kb: sent / SECONDS / f64::from(PLAYERS) / 1_000.0,
        }
    };
    let (all, found) = (measure(false), measure(true));
    let work = |cost: &Cost| cost.interest_mean + cost.encode_mean;
    let is_right = flying == SHIPS
        && seated == usize::from(PLAYERS)
        && hidden > SHIPS / 2
        && work(&found) < work(&all)
        && found.kb < all.kb / 2.0;
    check(
        is_right,
        format!(
            "{flying} ships with {seated} players, and {hidden} crafts and people are hidden from a player on average. When the host sends every ship: {all}. When it sends the ships that the sensors found: {found}"
        ),
    )
}

/// The probe group `unknown ships`.
pub fn probes() -> Checks {
    vec![
        ("nothing of an unknown ship is sent", left_out()),
        ("a ship comes into sight in time", comes_into_sight()),
        (
            "a player's game is right about a ship that comes and goes",
            ahead_of_the_host(),
        ),
        ("a crew and a squad see the same ships", crews_and_squads()),
    ]
}

/// The probe group `hosts of unknown ships`. It measures time.
pub fn host_probes() -> Checks {
    vec![("64 players among 300 ships", cost())]
}
