//! Checks of fair hits. A player with a slow connection sees the others late. The
//! shots of that player hit what the player saw.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use collision::{BoxWorld, UNIT};
use net::netem::Conditions;
use net::session::client::Frame;
use net::session::msg::{InstallRequest, LevelRequest};
use net::session::probes::{self, Joiner, Scenario, Setup};
use net::session::sessions::{self, Expect};
use record::{ContentRecords, parse_record_toml};
use sim::action::Action;
use sim::combat::FriendlyFire;
use sim::math::{atan2_deg, sub};
use sim::motion::AnimTable;
use sim::moves::view_angles;
use sim::probe::{Checks, check};
use sim::{
    Command, Guests, Level, Presented, Seat, SimWorld, Snapshot, StepReason, TickInput, TickRate,
    WorldConfig, buttons,
};
use sim_core::universe::CellKind;
use sim_core::{CraftPos, InternId, Medium, PartInstanceId, SimId};
use sim_world::craft::{CraftShot, RigidState};
use sim_world::input::VehicleAxes;
use vehicle_api::VehicleCatalog;

use crate::guns::{ARMED, Fight, HUB_M, Numbers, STATION, WHOLE, firing, numbers, vehicles_of};
use crate::{BIKE, CELL, COURIER, Drive, PLAYER, TICKS_A_SECOND, checked, length, vehicles};

/// The longest time that the rulebook goes back, in milliseconds.
const MOST_LAG_MS: u16 = 400;

/// A station crosses the way of the shots, as in the group `vehicle guns`. The
/// player sees it `lag_ms` late. Every shot hits that hits in the player's
/// picture, and no other one does.
fn crossing(lag_ms: u16) -> Result<(i32, i32, usize), String> {
    const FAR_M: f32 = 400.0;
    const SPEED: f32 = 200.0;
    const START_M: f32 = -260.0;
    let mut fight = Fight::new()?;
    let Numbers { damage, speed, .. } = numbers(vehicles_of(&fight))?;
    let station = fight.target(STATION, [FAR_M, START_M, 0.0], 0.0, [0.0, SPEED, 0.0])?;
    let (whole, middle) = (fight.hull(station)?, fight.middle()?);
    let start_ms = fight.drive.snapshot()?.time_ms;
    // The host remembers the station from its first tick on.
    fight.wait(0.5);
    fight.drive.lag_ms = lag_ms;
    let fired = fight.fire(2 * TICKS_A_SECOND)?;
    fight.wait(1.5);
    let hits = (whole - fight.hull(station)?) / damage;
    let meets = |shot: &&CraftShot| {
        let from = shot.from.metres_f32();
        let seen_ms = shot.start_ms as f32 - f32::from(lag_ms.min(MOST_LAG_MS));
        let seen_at = (seen_ms - start_ms as f32) / 1_000.0;
        let far = FAR_M - (from[0] - middle[0]);
        [far - HUB_M, far + HUB_M].iter().any(|far| {
            let y = START_M + SPEED * (seen_at + far / speed);
            (from[1] - middle[1] - y).abs() <= HUB_M
        })
    };
    let wanted = fired.iter().filter(meets).count() as i32;
    Ok((hits, wanted, fired.len()))
}

fn hits_what_was_seen() -> Result<String, String> {
    let mut said = Vec::new();
    let mut right = true;
    for lag_ms in [0, 75, 250, 400, 2_000] {
        let (hits, wanted, fired) = crossing(lag_ms)?;
        right &= hits == wanted && wanted > 0 && (wanted as usize) < fired;
        said.push(format!(
            "{hits} of {fired} with {lag_ms} ms ({wanted} are right)"
        ));
    }
    check(right, format!("hits: {}", said.join(", ")))
}

/// A station that is so near that every shot has met it before the host hears of
/// the shot. The station has gone out of the way by then.
fn hits_the_past() -> Result<String, String> {
    const LAG_MS: u16 = 250;
    const SPEED: f32 = 400.0;
    let run = |lag_ms: u16| -> Result<(i32, usize), String> {
        let mut fight = Fight::new()?;
        let damage = numbers(vehicles_of(&fight))?.damage;
        // It is in front of the ship after 0.5 s, and 100 m further when the host
        // hears of the shots.
        let start = -SPEED * (0.5 + f32::from(LAG_MS) / 1_000.0);
        let station = fight.target(
            STATION,
            [60.0, start + SPEED * 0.25, 0.0],
            0.0,
            [0.0, SPEED, 0.0],
        )?;
        let whole = fight.hull(station)?;
        fight.wait(0.5 + f32::from(LAG_MS) / 1_000.0);
        fight.drive.lag_ms = lag_ms;
        fight.drive.step(firing(), None);
        let flying = fight.shots()?.len();
        Ok(((whole - fight.hull(station)?) / damage, flying))
    };
    let ((late, flying), (prompt, others)) = (run(LAG_MS)?, run(0)?);
    check(
        late == 2 && flying == 0 && prompt == 0 && others == 2,
        format!(
            "{late} of 2 shots hit at once for a player who sees the station {LAG_MS} ms late, and {prompt} for one who sees it where it is"
        ),
    )
}

/// The copilot fires, and the pilot's seat only steers.
const TWO_SEATS: &str = r#"
schema = 1

[[records]]
record = "kjk.vehicles:vehicle/courier"
[records.fields.seats.pilot]
channels = ["flight"]
[records.fields.seats.copilot]
channels = ["weapon.0"]
"#;

/// A gunner who does not steer sees the own ship as late as all the others. The
/// shots start where the guns were in that picture.
fn gunner_sees_own_ship_late() -> Result<String, String> {
    const LAG_MS: u64 = 248;
    let own = parse_record_toml(TWO_SEATS, "two_seats.rec.toml")?;
    let records: ContentRecords =
        vehicle_builtin::records()?.with(&[("probe.two_seats".to_string(), own)])?;
    let mut drive = Drive::on_foot(BoxWorld::new(), checked(&records)?, true)?;
    let soles = crate::soles(&drive.character()?);
    let turning = (30.0, [0.0, 150.0, 20.0]);
    // The copilot's seat is where the player stands.
    let seat = vehicle_api::turned([30.0, 0.0, 0.0]).turn_f32([6.5, -0.6, -1.0]);
    let at = std::array::from_fn(|axis| soles[axis] - seat[axis]);
    drive.craft = crate::guns::put(&mut drive, COURIER, at, turning, (WHOLE, None))?;
    drive.enter(1);
    drive.seated(1)?;
    drive.lag_ms = LAG_MS as u16;
    let mut places: BTreeMap<u64, RigidState> = BTreeMap::new();
    let (mut worst, mut fired) = (0.0_f32, 0);
    for nth in 0..TICKS_A_SECOND {
        let command = if nth < 50 {
            Command::default()
        } else {
            firing()
        };
        drive.step(command, None);
        let snapshot = drive.snapshot()?;
        places.insert(snapshot.time_ms, drive.body()?.body);
        for shot in (snapshot.shots.iter()).filter(|shot| shot.start_ms == snapshot.time_ms) {
            let gun = (drive.catalog().vehicle(InternId::of(COURIER)))
                .and_then(|vehicle| vehicle.hardpoints.get(1 + usize::from(shot.gun)))
                .ok_or("the ship has no such gun")?;
            let then = places
                .get(&(shot.start_ms - LAG_MS))
                .ok_or("no place is known")?;
            let place = CraftPos::from_metres(then.point(gun.record.at)).ok_or("out of reach")?;
            worst = worst.max(length(shot.from.minus(place)));
            fired += 1;
        }
    }
    let moved = {
        let [first, last] = [places.values().next(), places.values().next_back()];
        first
            .zip(last)
            .map_or(0.0, |(a, b)| length(b.pos.minus(a.pos)))
    };
    check(
        worst < 0.001 && fired > 4 && moved > 20.0,
        format!(
            "{fired} shots start at most {:.2} mm from where the guns were {LAG_MS} ms before. The ship moved {moved:.0} m",
            worst * 1_000.0
        ),
    )
}

/// Shots that nobody dies of.
const WEAK: &str = r#"
[[records]]
record = "kjk.vehicles:shot/light_laser"
[records.fields]
damage = 1
"#;

/// A player walks through the shots of a bike. Those shots hit that hit the walker
/// in the gunner's picture. The result has the numbers of the shots that hit, of
/// those that are right and of all.
fn walker(lag_ms: u16) -> Result<(Vec<usize>, Vec<usize>, usize), String> {
    const WALKER: Seat = Seat(1);
    let own = parse_record_toml(&format!("{ARMED}{WEAK}"), "armed.rec.toml")?;
    let records = vehicle_builtin::records()?.with(&[("probe.armed".to_string(), own)])?;
    let level = Level::new(
        "ground",
        Arc::new(BoxWorld::floor(1_000.0, 0.0, 1.0)),
        Arc::new(AnimTable::stand_in()),
    )
    .with_stage_plugins(Vec::new())
    .with_friendly_fire(FriendlyFire::Full)
    .with_vehicles(Arc::new(checked(&records)?));
    let mut drive = Drive::with_seats(level, false, 2)?;
    let soles = crate::soles(&drive.character()?);
    let at = [soles[0], soles[1] + 2.0, soles[2] + 0.9];
    drive.craft = crate::guns::put(&mut drive, BIKE, at, (0.0, [0.0; 3]), (WHOLE, None))?;
    drive.enter(0);
    drive.seated(0)?;
    let step = |drive: &mut Drive, way: (f32, i8), command: Command| -> Result<Snapshot, String> {
        let mut input = TickInput::default();
        input.insert(PLAYER, command);
        input.set_view_lag(PLAYER, lag_ms);
        let walks = Command {
            forward: way.1,
            angles: view_angles(0.0, way.0),
            ..Command::default()
        };
        input.insert(WALKER, walks);
        drive.tick(&input);
        drive.snapshot()
    };
    // Away from the bike and to its right, and then to the left through the shots.
    for (yaw, seconds) in [(0.0, 3), (-90.0, 1), (90.0, 0)] {
        for _ in 0..seconds * TICKS_A_SECOND {
            step(&mut drive, (yaw, 127), Command::default())?;
        }
    }
    let mut places: BTreeMap<u64, [f32; 3]> = BTreeMap::new();
    let mut fired: Vec<u64> = Vec::new();
    let (mut hits, mut before) = (Vec::new(), (0, 0));
    for nth in 0..8 * TICKS_A_SECOND {
        // The gun waits until the host has seen the walker for long enough.
        let shoots = if nth < 60 {
            Command::default()
        } else {
            firing()
        };
        let snapshot = step(&mut drive, (90.0, 45), shoots)?;
        let walker = snapshot.body(WALKER).ok_or("the walker is gone")?;
        places.insert(snapshot.time_ms, walker.position);
        let hp = walker.fighter.ok_or("the walker cannot be hit")?.hp;
        let systems = drive.state()?.systems.ok_or("the bike has no gun")?;
        let wait_ms = systems.parts.first().ok_or("the bike has no gun")?.wait_ms;
        if wait_ms > before.1 {
            fired.push(snapshot.time_ms);
        }
        if hp < before.0 {
            // The way takes much less time than the wait between two shots.
            hits.push(fired.len().saturating_sub(1));
        }
        before = (hp, wait_ms);
    }
    let gun = drive
        .body()?
        .body
        .point([3.4, 0.0, 0.0])
        .map(|part| part as f32);
    let speed = {
        let part = InternId::of("kjk.vehicles:part/light_laser_cannon");
        let gun = drive.catalog().gun(part).ok_or("there is no such gun")?;
        gun.shot.record.speed_m_s
    };
    // The box of a character is 0.76 m wide, and the shot adds 0.1 m on each side.
    let reach = 15.0 * UNIT + 0.1;
    let is_hit = |fired_at: u64| {
        let seen_ms = fired_at - u64::from(lag_ms);
        let place = |at_ms: u64| places.range(at_ms..).next().map(|(_, place)| *place);
        let far = place(seen_ms).map_or(0.0, |place| place[0] - gun[0]);
        let flight_ms = (far / speed * 1_000.0) as u64;
        place(seen_ms + flight_ms).is_some_and(|place| (place[1] - gun[1]).abs() <= reach)
    };
    let wanted = (fired.iter().enumerate())
        .filter(|(_, at)| is_hit(**at))
        .map(|(nth, _)| nth)
        .collect();
    Ok((hits, wanted, fired.len()))
}

fn hits_a_walker() -> Result<String, String> {
    let mut said = Vec::new();
    let mut right = true;
    let mut all = Vec::new();
    for lag_ms in [0, 250, 400] {
        let (hits, wanted, fired) = walker(lag_ms)?;
        right &= hits == wanted && !wanted.is_empty() && wanted.len() < fired / 2;
        said.push(format!(
            "with {lag_ms} ms the shots {hits:?} of {fired} hit, and {wanted:?} are right"
        ));
        all.push(hits);
    }
    check(right && all[0] != all[2], said.join(". "))
}

/// Shots of a player with a slow connection hit the same when the origin of the
/// cell moves between two of them, or while they are in the air.
fn origin_moves() -> Result<String, String> {
    let run = |moves: bool| -> Result<(i32, usize), String> {
        let mut fight = Fight::in_the_void()?;
        let other = fight.target(STATION, [250.0, -260.0, 0.0], 0.0, [0.0, 200.0, 0.0])?;
        let whole = fight.hull(other)?;
        fight.wait(0.5);
        fight.drive.lag_ms = 250;
        let mut fired = 0;
        for nth in 0..16 {
            fired += fight.fire(TICKS_A_SECOND / 8)?.len();
            if moves {
                let to = if nth % 2 == 0 {
                    [40, -25, 7]
                } else {
                    [-31, 12, -9]
                };
                fight.drive.universe.rebase_frame(CELL, to)?;
            }
        }
        fight.wait(1.0);
        Ok((whole - fight.hull(other)?, fired))
    };
    let ((still, fired), (moved, _)) = (run(false)?, run(true)?);
    check(
        still == moved && still > 0,
        format!(
            "{fired} shots took {moved} points with 16 moves of the origin and {still} without"
        ),
    )
}

/// The two players of a duel.
const FIGHTERS: [Seat; 2] = [Seat(1), Seat(2)];

/// When the two start to fight, in ticks.
const STARTS_AT: u64 = 500;

/// How long a duel lasts, in seconds.
const DUEL_S: u64 = 40;

/// What a player saw of one own shot.
#[derive(Debug, Clone, Copy)]
struct Seen {
    shot: CraftShot,
    /// Where it was drawn last, and where the other ship was drawn then.
    last: Option<(CraftPos, RigidState)>,
    hit: bool,
}

/// What one player sees now.
#[derive(Default)]
struct Eyes {
    /// The other ship, and the time from which the picture of it is.
    other: Option<(RigidState, f64)>,
    shots: BTreeMap<(u64, u8), Seen>,
    /// The sum of the lags of all frames, in milliseconds, and their number.
    lag: (f64, u32),
}

/// Two guests fly couriers and fire at each other.
struct Duel {
    level: Level,
    crafts: [SimId; 2],
    seed: u64,
    /// How far the host goes back for a shot, in milliseconds.
    rewind_ms: u64,
    eyes: [Eyes; 2],
    /// The hits on the ship of the other one, by the time at which the shot was
    /// fired.
    hits: [BTreeMap<u64, u32>; 2],
    /// When the guns of each ship fired.
    fired: [BTreeSet<u64>; 2],
    /// The hull of each ship and the shots in the air after the last tick.
    last: ([i32; 2], Vec<CraftShot>),
    damage: i32,
}

fn craft_in(snapshot: &Snapshot, id: SimId) -> Option<&sim_world::craft::CraftState> {
    let (_, state) = (snapshot.crafts.iter()).find(|(other, _)| *other == id)?;
    Some(state)
}

fn body_in(snapshot: &Snapshot, id: SimId) -> Option<RigidState> {
    Some(craft_in(snapshot, id)?.body.as_ref()?.body)
}

/// The time that `shown` is at, and where it has the craft `id`.
fn shown(shown: &Presented, id: SimId) -> Option<(f64, RigidState)> {
    let (from, to) = (shown.previous(), shown.current());
    let share = f64::from(shown.alpha());
    let at_ms = from.time_ms as f64 + share * (to.time_ms as f64 - from.time_ms as f64);
    let body = body_in(from, id)?.between(&body_in(to, id)?, share);
    Some((at_ms, body))
}

impl Duel {
    fn new(seed: u64, rewind_ms: u64) -> Result<Self, String> {
        let catalog = Arc::new(vehicles()?);
        let level = Level::new(
            "duel",
            Arc::new(BoxWorld::new()),
            Arc::new(AnimTable::stand_in()),
        )
        .with_stage_plugins(Vec::new())
        .with_vehicles(Arc::clone(&catalog))
        .with_friendly_fire(FriendlyFire::Full)
        .with_kind(CellKind::Space);
        Ok(Self {
            level,
            crafts: [SimId(u32::MAX); 2],
            seed,
            rewind_ms,
            eyes: Default::default(),
            hits: Default::default(),
            last: ([0; 2], Vec::new()),
            fired: Default::default(),
            damage: numbers(&catalog)?.damage,
        })
    }

    fn catalog(&self) -> &VehicleCatalog {
        self.level.vehicles()
    }

    /// The world with both guests in their ships, 600 m from each other.
    fn world(&mut self) -> Result<SimWorld, String> {
        let config = WorldConfig {
            seats: 3,
            guests: Guests::Avatars,
            ..WorldConfig::one_seat()
        };
        let mut world =
            SimWorld::new(config, self.level.clone()).map_err(|error| format!("{error:?}"))?;
        let mut rules = (*world.rule_book()).clone();
        rules.sabers.lag.rewind_ms = self.rewind_ms;
        let rules = Arc::new(rules);
        let catalog = Arc::clone(self.level.vehicles());
        let def = (catalog.vehicle(InternId::of(COURIER))).ok_or("there is no such vehicle")?;
        let msec = TickRate::default().msec(1);
        for (nth, player) in FIGHTERS.into_iter().enumerate() {
            // The ship is where its pilot stands. Afterwards it goes to its place.
            let stands = [2.0 * (nth as f64 + 1.0) - 6.5, -0.6, 1.0];
            let at = CraftPos::from_metres(stands).ok_or("the place is out of reach")?;
            let mut parts = 0;
            let at = RigidState::at(at, vehicle_api::turned([0.0; 3]));
            let mut craft = catalog.new_craft(def, at, Medium::Vacuum, || {
                parts += 1;
                PartInstanceId(parts)
            });
            crate::guns::only_guns(&catalog, &mut craft);
            // Neither ship is ever out of action.
            if let Some(systems) = &mut craft.systems {
                systems.hull = 10_000_000;
            }
            let vehicle = world.spawn_craft(&craft).ok_or("no number is left")?;
            self.crafts[nth] = vehicle;
            let mut input = TickInput::default();
            input.act(player, Action::EnterSeat { vehicle, seat: 0 });
            let tick = nth as u64 + 1;
            let mut snapshot = sim::step(&mut world, tick, &input, msec, StepReason::Authority);
            let place = [f64::from(nth as u32) * 600.0, 0.0, 100.0];
            let place = CraftPos::from_metres(place).ok_or("the place is out of reach")?;
            let turn = vehicle_api::turned([nth as f32 * 180.0, 0.0, 0.0]);
            let (_, state) = (snapshot.crafts.iter_mut())
                .find(|(id, _)| *id == vehicle)
                .ok_or("a ship is gone")?;
            let seats = state.seats.as_ref().ok_or("the ship has no seats")?;
            if seats.0[0].occupant.is_none() {
                return Err(format!("the pilot {nth} did not get into the ship"));
            }
            state.body.as_mut().ok_or("the ship has no body")?.body = RigidState::at(place, turn);
            world = SimWorld::from_snapshot(&snapshot, self.level.clone())
                .map_err(|error| error.to_string())?;
            world.set_rules(Arc::clone(&rules));
        }
        Ok(world)
    }

    /// The controls of a pilot who turns the nose to where the shots meet the
    /// other ship, and who slides to the sides all the time.
    fn flies(&self, nth: usize, tick: u64, own: &RigidState) -> Option<Command> {
        let (other, _) = self.eyes[nth].other?;
        let speed = numbers(self.catalog()).ok()?.speed;
        let to = other.pos.minus(own.pos);
        let away = sub(other.vel, own.vel);
        let far = length(to);
        let mut flight = far / speed;
        for _ in 0..3 {
            let place: [f32; 3] = std::array::from_fn(|axis| to[axis] + away[axis] * flight);
            flight = length(place) / speed;
        }
        let aim = std::array::from_fn(|axis| to[axis] + away[axis] * flight);
        let aim = own.rot.inverse().turn_f32(aim);
        let flat = (aim[0] * aim[0] + aim[1] * aim[1]).sqrt();
        let (left, up) = (atan2_deg(aim[1], aim[0]), atan2_deg(aim[2], flat));
        let random = |every: u64, of: u64| {
            let mut mixed = (tick / every + 1)
                .wrapping_mul(0x9e37_79b9_7f4a_7c15)
                .wrapping_add(self.seed ^ (of + 10 * nth as u64) << 32);
            mixed ^= mixed >> 29;
            mixed = mixed.wrapping_mul(0xbf58_476d_1ce4_e5b9);
            (mixed >> 40) as f32 / (1_u64 << 24) as f32 * 2.0 - 1.0
        };
        let axis = |share: f32| (share.clamp(-1.0, 1.0) * 127.0) as i8;
        Some(Command {
            forward: axis((far - 250.0) / 100.0),
            right: axis(random(110, 1) * 4.0),
            up: axis(random(90, 2) * 4.0),
            buttons: if left.abs() < 4.0 && up.abs() < 4.0 {
                buttons::ATTACK
            } else {
                0
            },
            vehicle_axes: VehicleAxes::new([up / 12.0, left / 12.0, 0.0]),
            ..Command::default()
        })
    }
}

impl Scenario for Duel {
    fn start(&mut self) -> (SimWorld, Level, LevelRequest) {
        let world = (self.world()).unwrap_or_else(|error| panic!("the duel: {error}"));
        let level = self.level.clone();
        let request = LevelRequest::Stage(level.id());
        (world, level, request)
    }

    fn command(&mut self, seat: Seat, tick: u64, view: Option<&Snapshot>) -> Option<Command> {
        let nth = FIGHTERS.iter().position(|own| *own == seat);
        let own = nth
            .filter(|_| tick >= STARTS_AT)
            .and_then(|nth| Some((nth, body_in(view?, self.crafts[nth])?)));
        let flown = own.and_then(|(nth, own)| self.flies(nth, tick, &own));
        Some(flown.unwrap_or_else(Command::default))
    }

    fn shows(&mut self, seat: Seat, frame: &Frame<'_>) {
        let Some(nth) = FIGHTERS.iter().position(|own| *own == seat) else {
            return;
        };
        let (own, other) = (self.crafts[nth], self.crafts[1 - nth]);
        let Some((own_ms, _)) = shown(frame.predicted, own) else {
            return;
        };
        let Some((other_ms, body)) = shown(frame.remote, other) else {
            return;
        };
        let catalog = Arc::clone(self.level.vehicles());
        let vehicle = catalog.vehicle(InternId::of(COURIER));
        let eyes = &mut self.eyes[nth];
        eyes.other = Some((body, other_ms));
        eyes.lag = (eyes.lag.0 + own_ms - other_ms, eyes.lag.1 + 1);
        for shot in &frame.predicted.current().shots {
            // The first picture of a shot comes from the player's own computer.
            if shot.shooter == own {
                let seen = Seen {
                    shot: *shot,
                    last: None,
                    hit: false,
                };
                (eyes.shots.entry((shot.start_ms, shot.gun))).or_insert(seen);
            }
        }
        for seen in eyes.shots.values_mut().filter(|seen| !seen.hit) {
            // The game draws the shots at the time of the other ship's picture.
            let age_ms = other_ms - seen.shot.from_ms() as f64;
            let Some(kind) = catalog.shot(seen.shot.kind) else {
                continue;
            };
            if age_ms < 0.0 || age_ms > f64::from(kind.record.life_ms) {
                continue;
            }
            let flown = seen
                .shot
                .vel
                .map(|speed| f64::from(speed) * age_ms / 1_000.0);
            let Some(at) = seen.shot.from.past(flown) else {
                continue;
            };
            // A new shot was at the gun when the other ship was as many
            // milliseconds further back.
            let (from, was) = seen.last.unwrap_or_else(|| {
                let back = body.vel.map(|speed| f64::from(-speed) * age_ms / 1_000.0);
                let mut was = body;
                was.pos = body.pos.past(back).unwrap_or(body.pos);
                (seen.shot.from, was)
            });
            let ends = [(from, was), (at, body)]
                .map(|(at, body)| body.rot.inverse().turn_f32(at.minus(body.pos)));
            let struck = vehicle
                .and_then(|vehicle| vehicle.struck(ends[0], ends[1], kind.record.radius_m, 1.0));
            seen.hit = struck.is_some();
            seen.last = Some((at, body));
        }
    }

    fn level(&mut self, _: &LevelRequest) -> Result<Level, String> {
        Ok(self.level.clone())
    }

    fn plan(&mut self, request: &InstallRequest) -> Result<Level, String> {
        Err(format!("{}: nobody leaves the duel", request.module))
    }

    fn install_after(&mut self, snapshot: &Snapshot) -> Option<InstallRequest> {
        let hulls = self.crafts.map(|craft| {
            let systems = craft_in(snapshot, craft).and_then(|state| state.systems.as_ref());
            systems.map_or(0, |systems| systems.hull)
        });
        let (old_hulls, old_shots) =
            std::mem::replace(&mut self.last, (hulls, snapshot.shots.clone()));
        for nth in 0..2 {
            let ours = |shot: &&CraftShot| shot.shooter == self.crafts[nth];
            self.fired[nth].extend(snapshot.shots.iter().filter(ours).map(|shot| shot.start_ms));
            let mut hits = ((old_hulls[1 - nth] - hulls[1 - nth]).max(0) / self.damage) as u32;
            for shot in old_shots.iter().filter(ours) {
                let flies = (snapshot.shots.iter()).any(|other| {
                    (other.start_ms, other.shooter, other.gun)
                        == (shot.start_ms, shot.shooter, shot.gun)
                });
                let kind = self.level.vehicles().shot(shot.kind);
                let life_ms = kind.map_or(0, |kind| u64::from(kind.record.life_ms));
                if !flies && hits > 0 && snapshot.time_ms < shot.from_ms() + life_ms {
                    *self.hits[nth].entry(shot.start_ms).or_default() += 1;
                    hits -= 1;
                }
            }
            // The others hit as soon as the host heard of them.
            if hits > 0 {
                *self.hits[nth].entry(snapshot.time_ms).or_default() += hits;
                self.fired[nth].insert(snapshot.time_ms);
            }
        }
        None
    }
}

/// How the two pictures of a duel agree.
#[derive(Debug, Default)]
struct Verdict {
    /// How often the guns fired in both pictures, and in one of them only. A
    /// command that is lost comes late or not at all.
    fired: usize,
    lost: usize,
    /// Hits that the host counted, and those that the players saw.
    counted: u32,
    seen: u32,
    /// Shots that hit in one of the two pictures only.
    differ: u32,
    lag_ms: f64,
    broken: Vec<String>,
}

fn duel(conditions: Conditions, seed: u64, rewind_ms: u64) -> Result<Verdict, String> {
    let joiner = Joiner {
        at_us: 0,
        frame_us: 16_667,
        plan_us: 50_000,
    };
    let setup = Setup {
        name: "duel".into(),
        clients: vec![joiner; 3],
        own_first: true,
        filtered: false,
        conditions,
        seconds: DUEL_S,
        every: 2,
        seed,
        load_wait_us: 5_000_000,
        host_plan_us: 0,
        corrupt_ppm: 0,
        cut: None,
        hold: None,
        host_frame_us: 0,
        hitches: Default::default(),
        margins: Default::default(),
        rewinds: Default::default(),
        kill_threads_at_us: None,
    };
    let mut duel = Duel::new(seed, rewind_ms)?;
    let report = probes::run(&mut duel, &setup);
    let mut verdict = Verdict {
        broken: (sessions::checks(&report, Expect::Lossy).iter())
            .filter(|check| check.failed())
            .map(|check| format!("{}: {}", check.name, check.detail))
            .collect(),
        ..Verdict::default()
    };
    for (nth, eyes) in duel.eyes.iter().enumerate() {
        let mut seen: BTreeMap<u64, u32> = BTreeMap::new();
        for ((start_ms, _), shot) in &eyes.shots {
            *seen.entry(*start_ms).or_default() += u32::from(shot.hit);
        }
        let fired = &duel.fired[nth];
        let both = seen.keys().filter(|at| fired.contains(at)).count();
        verdict.fired += both;
        verdict.lost += seen.len() + fired.len() - 2 * both;
        for (at, seen) in seen.iter().filter(|(at, _)| fired.contains(at)) {
            let counted = duel.hits[nth].get(at).copied().unwrap_or(0);
            verdict.seen += seen;
            verdict.counted += counted;
            verdict.differ += seen.abs_diff(counted);
        }
        verdict.lag_ms = verdict
            .lag_ms
            .max(eyes.lag.0 / f64::from(eyes.lag.1.max(1)));
    }
    Ok(verdict)
}

/// Two pilots at 250 ms of delay fight. Nearly every shot that hits in the picture
/// of the pilot who fired it hits for the host too, and the other way round.
/// Without the look into the past most of them would not.
fn fair_duel() -> Result<String, String> {
    const DUELS: u64 = 4;
    let all = |rewind_ms: u64| -> Result<Verdict, String> {
        let fought: Vec<Result<Verdict, String>> = std::thread::scope(|scope| {
            let running: Vec<_> = (0..DUELS)
                .map(|nth| {
                    let line = probes::conditions(125, 15, 8, 1);
                    scope.spawn(move || duel(line, 40 + nth, rewind_ms))
                })
                .collect();
            (running.into_iter())
                .map(|duel| {
                    duel.join()
                        .unwrap_or_else(|_| Err("the duel broke down".into()))
                })
                .collect()
        });
        let mut sum = Verdict::default();
        for duel in fought {
            let duel = duel?;
            sum.fired += duel.fired;
            sum.lost += duel.lost;
            sum.counted += duel.counted;
            sum.seen += duel.seen;
            sum.differ += duel.differ;
            sum.lag_ms = sum.lag_ms.max(duel.lag_ms);
            sum.broken.extend(duel.broken);
        }
        Ok(sum)
    };
    let (fair, without) = (all(u64::from(MOST_LAG_MS))?, all(0)?);
    let share = |of: &Verdict| of.differ as f32 / of.seen.max(1) as f32;
    check(
        share(&fair) < 0.05 && share(&without) > 0.3 && fair.seen > 100,
        format!(
            "the pilots saw the other ship {:.0} ms late. They fired {} times, and {} more times in one of the two pictures only. They saw {} hits. The host counted {}, and {} shots hit in one of the two pictures only. Without the look into the past it is {} for {} hits. {}",
            fair.lag_ms,
            fair.fired,
            fair.lost,
            fair.seen,
            fair.counted,
            fair.differ,
            without.differ,
            without.seen,
            fair.broken.join("; ")
        ),
    )
}

/// The probe group `fair hits`.
pub fn probes() -> Checks {
    vec![
        ("a shot hits what the pilot saw", hits_what_was_seen()),
        ("a shot hits a ship that is gone by now", hits_the_past()),
        (
            "a gunner who does not steer fires from the ship as seen",
            gunner_sees_own_ship_late(),
        ),
        ("a walker is hit where the gunner saw them", hits_a_walker()),
        ("a move of the origin changes no hit", origin_moves()),
        ("two pilots with 250 ms of delay fight fairly", fair_duel()),
    ]
}
