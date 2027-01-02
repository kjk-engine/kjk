//! Checks of a vehicle over a bad network.
//!
//! A host and two guests play one session in virtual time. One guest drives a
//! speeder bike or flies a courier, and the other one rides along. The driver's
//! computer shows the vehicle before the host has moved it. The checks compare
//! the two afterwards, tick by tick. The difference is what the driver's computer
//! has to correct.

use std::collections::BTreeMap;
use std::sync::Arc;

use collision::{BoxWorld, Solid};
use net::netem::Conditions;
use net::session::contacts::SeatContacts;
use net::session::msg::{InstallRequest, LevelRequest};
use net::session::probes::{self, Joiner, Report, Scenario, Setup};
use net::session::sessions::{self, Expect};
use sim::action::Action;
use sim::interest::AddedInterest;
use sim::motion::AnimTable;
use sim::probe::{Checks, check};
use sim::{
    Command, Guests, Level, Seat, SimWorld, Snapshot, StepReason, TickInput, TickRate, WorldConfig,
    buttons,
};
use sim_core::universe::CellKind;
use sim_core::{CraftPos, DetQuat, InternId, Medium, PartInstanceId, SimId};
use sim_world::craft::{Course, Helm, HelmSide, RigidState, vehicle_buttons};
use sim_world::input::VehicleAxes;
use universe_host::probes::player::Player;
use universe_host::probes::rig::{Begun, Rig};

use crate::crew::craft_in;
use crate::guns::{STATION, put_as};
use crate::rooms::{OnlySpace, drive_in, empty_space};
use crate::{BIKE, CELL, COURIER, length, soles, vehicles};

const DRIVER: Seat = Seat(1);
const PASSENGER: Seat = Seat(2);

/// The most that the driver's vehicle may be off, in metres.
const MOST_OFF_M: f32 = 0.25;

/// How far each ride has to end from its start, in metres. A vehicle that stands
/// still is never off.
const MOVES_M: f32 = 20.0;

/// How many rides each check makes. The six checks have different delays and vehicles, so two rides
/// of each are enough.
const RIDES: u64 = 2;

/// From this delay on a session may need more than 2 seconds to settle.
const SLOW_MS: u64 = 250;
/// The name of the session's own check of that.
const CLOCKS: &str = "clocks: lead and remote delay";

/// How long a session lasts, in seconds.
const SECONDS: u64 = 30;

/// When the driver starts to drive, in ticks. Before that the driver's computer
/// finds out how far ahead of the host it has to be.
const STARTS_AT: u64 = 375;

/// When the driver of a ship that flies by itself takes the controls, in ticks.
const STEERS_AT: u64 = 2_500;

/// Where the station is that such a ship flies around, in metres.
const STATION_AT: [f64; 3] = [900.0, 300.0, 60.0];

/// How far apart the pillars on the ground stand, in metres.
const PILLARS_M: f32 = 60.0;

/// What the guests ride in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Vehicle {
    /// A bike on a flat ground with pillars.
    Bike,
    /// A ship in empty space.
    Ship,
    /// A ship that flies around a station by itself, until the driver steers it.
    Ordered,
}

/// A driver, a passenger and their vehicle.
struct Ride {
    level: Level,
    kind: Vehicle,
    craft: SimId,
    seed: u64,
    /// Where the host had the vehicle after each tick.
    host: BTreeMap<u64, RigidState>,
    /// Where the driver's computer first showed the vehicle for a tick.
    shown: BTreeMap<u64, RigidState>,
    /// What the host told each player about the ships around, newest last.
    pub(crate) told: BTreeMap<Seat, Vec<SeatContacts>>,
    /// The last snapshot of the host.
    pub(crate) last: Option<Snapshot>,
}

/// The ground of the bike.
fn pillars() -> BoxWorld {
    let mut ground = BoxWorld::floor(2_000.0, 0.0, 1.0);
    for (x, y) in (-6..=6).flat_map(|x| (-6..=6).map(move |y| (x, y))) {
        // The middle stays free for the start.
        if (x, y) != (0, 0) {
            let at = [x as f32 * PILLARS_M, y as f32 * PILLARS_M];
            let [low, high] = [-1.0, 1.0].map(|side| at.map(|middle| middle + side));
            ground = ground.with(Solid::level(
                [low[0], low[1], -1.0],
                [high[0], high[1], 6.0],
            ));
        }
    }
    ground
}

impl Ride {
    fn new(kind: Vehicle, seed: u64) -> Result<Self, String> {
        let (ground, place) = match kind {
            Vehicle::Bike => (pillars(), CellKind::Module),
            Vehicle::Ship | Vehicle::Ordered => (BoxWorld::new(), CellKind::Space),
        };
        let level = Level::new("ride", Arc::new(ground), Arc::new(AnimTable::stand_in()))
            .with_stage_plugins(Vec::new())
            .with_vehicles(Arc::new(vehicles()?))
            .with_kind(place);
        Ok(Self {
            level,
            kind,
            craft: SimId(u32::MAX),
            seed,
            host: BTreeMap::new(),
            shown: BTreeMap::new(),
            told: BTreeMap::new(),
            last: None,
        })
    }

    fn vehicle_in(&self, snapshot: &Snapshot) -> Option<RigidState> {
        let (_, state) = (snapshot.crafts.iter()).find(|(id, _)| *id == self.craft)?;
        state.body.map(|craft| craft.body)
    }

    /// The world with both guests in their seats.
    fn world(&mut self) -> Result<SimWorld, String> {
        let config = WorldConfig {
            seats: 3,
            guests: Guests::Avatars,
            ..WorldConfig::one_seat()
        };
        let mut world =
            SimWorld::new(config, self.level.clone()).map_err(|error| format!("{error:?}"))?;
        let catalog = Arc::clone(self.level.vehicles());
        let (name, at, medium) = match self.kind {
            Vehicle::Bike => (BIKE, [3.0, 1.5, 0.9], Medium::Air),
            // The seats are in the nose, 6.5 m in front of the middle.
            Vehicle::Ship | Vehicle::Ordered => (COURIER, [-3.5, 1.0, 1.0], Medium::Vacuum),
        };
        let def = (catalog.vehicle(InternId::of(name))).ok_or("there is no such vehicle")?;
        let at = CraftPos::from_metres(at).ok_or("the place is out of reach")?;
        let mut parts = 0;
        let at = RigidState::at(at, DetQuat::IDENTITY);
        let mut craft = catalog.new_craft(def, at, medium, || {
            parts += 1;
            PartInstanceId(parts)
        });
        if self.kind == Vehicle::Ordered {
            let def = (catalog.vehicle(InternId::of(STATION))).ok_or("there is no station")?;
            let at = CraftPos::from_metres(STATION_AT).ok_or("the place is out of reach")?;
            let at = RigidState::at(at, DetQuat::IDENTITY);
            let station = catalog.new_craft(def, at, medium, PartInstanceId::default);
            craft.helm = Some(Helm {
                course: Course::Keep {
                    to: world.spawn_craft(&station).ok_or("no number is left")?,
                    side: HelmSide::Left,
                    far_m: 600,
                },
                speed: 160,
                is_let_go: false,
            });
        }
        self.craft = world.spawn_craft(&craft).ok_or("no number is left")?;
        let mut input = TickInput::default();
        for (player, seat) in [(DRIVER, 0), (PASSENGER, 1)] {
            let vehicle = self.craft;
            input.act(player, Action::EnterSeat { vehicle, seat });
        }
        let msec = TickRate::default().msec(1);
        let snapshot = sim::step(&mut world, 1, &input, msec, StepReason::Authority);
        let seats = (snapshot.crafts.iter())
            .find(|(id, _)| *id == self.craft)
            .and_then(|(_, state)| state.seats.clone())
            .ok_or("the vehicle has no seats")?;
        if seats.0.iter().any(|seat| seat.occupant.is_none()) {
            return Err("a guest did not get into a seat".into());
        }
        Ok(world)
    }

    /// What the driver does at `tick`. The driver holds the throttle, turns to
    /// one side or the other two or three times in a second, and boosts, brakes
    /// and jumps now and then. A pilot also turns up and down, rolls, slides to the
    /// sides, fires, uses the afterburner and shares the power anew.
    fn drives(&self, tick: u64) -> Command {
        let starts_at = match self.kind {
            Vehicle::Ordered => STEERS_AT,
            Vehicle::Bike | Vehicle::Ship => STARTS_AT,
        };
        if tick < starts_at {
            return Command::default();
        }
        let random = |every: u64, of: u64| {
            let mut mixed = (tick / every + 1)
                .wrapping_mul(0x9e37_79b9_7f4a_7c15)
                .wrapping_add(self.seed ^ of << 32);
            mixed ^= mixed >> 29;
            mixed = mixed.wrapping_mul(0xbf58_476d_1ce4_e5b9);
            (mixed >> 40) as f32 / (1_u64 << 24) as f32
        };
        let mut held = 0;
        for (every, of, share, button) in [
            (150, 1, 0.3, vehicle_buttons::BOOST),
            (60, 2, 0.1, vehicle_buttons::BRAKE),
            (25, 3, 0.05, vehicle_buttons::JUMP),
        ] {
            if random(every, of) < share {
                held |= u64::from(button);
            }
        }
        if self.kind != Vehicle::Bike {
            if random(120, 10) < 0.3 {
                held |= u64::from(vehicle_buttons::SPECIAL);
            }
            if random(40, 11) < 0.15 {
                let first = (random(40, 12) * 4.0) as usize;
                held |= u64::from(vehicle_buttons::POWER[first.min(3)]);
            }
            let axis = |of| random(50, of) * 2.0 - 1.0;
            return Command {
                forward: 127,
                right: (axis(5) * 127.0) as i8,
                buttons: if random(100, 6) < 0.4 {
                    buttons::ATTACK
                } else {
                    0
                },
                extra: held,
                vehicle_axes: VehicleAxes::new([axis(7), axis(8), axis(9)]),
                ..Command::default()
            };
        }
        // More to the left than to the right, so the bike stays on the ground.
        let turn = random(50, 4) * 1.6 - 0.6;
        Command {
            forward: 127,
            extra: held,
            vehicle_axes: VehicleAxes::new([0.0, turn, 0.0]),
            ..Command::default()
        }
    }

    /// The most that the driver's computer was off, in metres and in degrees, and
    /// how many ticks were compared. The time before [`STARTS_AT`] does not count.
    fn off(&self) -> (f32, f32, usize) {
        let mut most = (0.0_f32, 0.0_f32);
        let mut compared = 0;
        for (tick, shown) in self.shown.range(STARTS_AT..) {
            let Some(host) = self.host.get(tick) else {
                continue;
            };
            compared += 1;
            let (a, b) = (shown.pos.metres(), host.pos.metres());
            let way = std::array::from_fn(|axis| (a[axis] - b[axis]) as f32);
            let [ahead, side, _] = [shown.rot, host.rot]
                .map(|rot| rot.turn_f32([1.0, 0.0, 0.0]))
                .into_iter()
                .reduce(|a, b| [a[0] * b[0] + a[1] * b[1], a[0] * b[1] - a[1] * b[0], 0.0])
                .unwrap_or([1.0, 0.0, 0.0]);
            most.0 = most.0.max(length(way));
            most.1 = most.1.max(side.atan2(ahead).to_degrees().abs());
        }
        (most.0, most.1, compared)
    }
}

impl Scenario for Ride {
    fn start(&mut self) -> (SimWorld, Level, LevelRequest) {
        let world = (self.world()).unwrap_or_else(|error| panic!("the ride: {error}"));
        let level = self.level.clone();
        let request = LevelRequest::Stage(level.id());
        (world, level, request)
    }

    fn command(&mut self, seat: Seat, tick: u64, view: Option<&Snapshot>) -> Option<Command> {
        if seat != DRIVER {
            return Some(Command::default());
        }
        if let Some(view) = view
            && let Some(craft) = self.vehicle_in(view)
        {
            self.shown.entry(view.tick).or_insert(craft);
        }
        Some(self.drives(tick))
    }

    fn level(&mut self, _: &LevelRequest) -> Result<Level, String> {
        Ok(self.level.clone())
    }

    fn plan(&mut self, request: &InstallRequest) -> Result<Level, String> {
        Err(format!("{}: nobody leaves this ground", request.module))
    }

    fn install_after(&mut self, snapshot: &Snapshot) -> Option<InstallRequest> {
        if let Some(craft) = self.vehicle_in(snapshot) {
            self.host.insert(snapshot.tick, craft);
        }
        if self.kind == Vehicle::Ordered {
            self.last = Some(snapshot.clone());
        }
        None
    }

    fn hears(&mut self, seat: Seat, contacts: &SeatContacts) {
        self.told.entry(seat).or_default().push(contacts.clone());
    }
}

/// Plays the ride with `conditions` on the way to each guest and back.
fn play(kind: Vehicle, conditions: Conditions, seed: u64) -> Result<(Ride, Report), String> {
    let joiner = Joiner {
        at_us: 0,
        frame_us: 16_667,
        plan_us: 50_000,
    };
    let setup = Setup {
        name: format!("{kind:?}"),
        clients: vec![joiner; 3],
        own_first: true,
        filtered: false,
        conditions,
        seconds: SECONDS,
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
    let mut ride = Ride::new(kind, seed)?;
    let report = probes::run(&mut ride, &setup);
    Ok((ride, report))
}

/// The ship that flies around a station, with 120 ms of delay and 5% loss. It is for the checks of
/// what the players know of the ships around.
#[allow(clippy::type_complexity)]
#[cfg(feature = "mods")]
pub(crate) fn around_a_station()
-> Result<(Level, BTreeMap<Seat, Vec<SeatContacts>>, Snapshot), String> {
    let conditions = probes::conditions(60, 10, 5, 1);
    let (ride, _) = play(Vehicle::Ordered, conditions, 7)?;
    let last = ride.last.ok_or("the host has no snapshot")?;
    Ok((ride.level, ride.told, last))
}

/// What one ride came to.
struct Ridden {
    metres: f32,
    degrees: f32,
    compared: usize,
    /// How far the vehicle was from its start in the end, in metres.
    far: f32,
    /// Checks of the session itself that failed.
    broken: Vec<String>,
}

fn ridden(kind: Vehicle, conditions: Conditions, seed: u64) -> Result<Ridden, String> {
    let (ride, report) = play(kind, conditions, seed)?;
    let (metres, degrees, compared) = ride.off();
    let broken = (sessions::checks(&report, Expect::Lossy).iter())
        .filter(|check| check.failed())
        .map(|check| format!("{}: {}", check.name, check.detail))
        .collect();
    let [first, last] = [ride.host.values().next(), ride.host.values().next_back()]
        .map(|body| body.map_or([0.0; 3], |body| body.pos.metres_f32()));
    Ok(Ridden {
        metres,
        degrees,
        compared,
        far: length(std::array::from_fn(|axis| last[axis] - first[axis])),
        broken,
    })
}

/// How bad a connection is.
struct Line {
    /// The delay of the whole way to the host and back.
    there_and_back_ms: u64,
    jitter_ms: u64,
    loss_percent: u64,
    /// How many packets in a row are lost at a time.
    burst: u64,
}

/// Several rides over the same connection. The worst one counts.
fn driven(kind: Vehicle, line: &Line) -> Result<String, String> {
    let way = line.there_and_back_ms / 2;
    let conditions = || probes::conditions(way, line.jitter_ms, line.loss_percent, line.burst);
    let rides: Vec<Result<Ridden, String>> = std::thread::scope(|scope| {
        let running: Vec<_> = (0..RIDES)
            .map(|nth| {
                scope.spawn(move || ridden(kind, conditions(), 1 + nth + line.there_and_back_ms))
            })
            .collect();
        (running.into_iter())
            .map(|ride| {
                ride.join()
                    .unwrap_or_else(|_| Err("the ride broke down".into()))
            })
            .collect()
    });
    let rides: Vec<Ridden> = rides.into_iter().collect::<Result<_, _>>()?;
    let most = |of: fn(&Ridden) -> f32| rides.iter().map(of).fold(0.0, f32::max);
    let (metres, degrees) = (most(|ride| ride.metres), most(|ride| ride.degrees));
    let compared: usize = rides.iter().map(|ride| ride.compared).sum();
    // The session checks itself whether its clocks have settled after 2 seconds.
    // With 8% loss at 250 ms they need a little longer in about one of a hundred
    // sessions, with or without a vehicle.
    let settles = line.there_and_back_ms < SLOW_MS;
    let broken: Vec<&str> = (rides.iter())
        .flat_map(|ride| ride.broken.iter().map(String::as_str))
        .filter(|broken| settles || !broken.contains(CLOCKS))
        .collect();
    let enough = (rides.iter()).all(|ride| ride.compared > 1_000 && ride.far > MOVES_M);
    check(
        metres <= MOST_OFF_M && enough && broken.is_empty(),
        format!(
            "{} ms of jitter and {}% loss: off by at most {metres:.3} m and {degrees:.2} degrees in {compared} ticks of {RIDES} rides. It came up to {:.0} m away from its start. {}",
            line.jitter_ms,
            line.loss_percent,
            most(|ride| ride.far),
            broken.join("; ")
        ),
    )
}

/// A player sits in a ship that does not move, so nothing changes in the player's cell. The
/// connection loses so many packets that the host sends to this player only every 8 ticks. The
/// game's client makes commands only for a short time past the newest snapshot of that cell, so
/// the snapshots have to come often enough.
fn rests() -> Result<String, String> {
    const WATCHED_S: f64 = 20.0;
    let space = empty_space()?;
    let mut drive = drive_in(&space, 1, 1)?;
    let from = soles(&drive.character()?);
    let at = [from[0] - 6.5, from[1] - 0.6, from[2] + 0.4];
    let vehicle = put_as(&mut drive, COURIER, at, (0.0, [0.0; 3]), |_| {})?;
    let mut input = TickInput::default();
    input.act(Seat(0), Action::EnterSeat { vehicle, seat: 0 });
    drive.tick(&input);
    drive.universe.set_space_lives(true);
    let mut rig = Rig::begin(Begun {
        seats: 1,
        link: probes::conditions(60, 5, 12, 1),
        universe: drive.universe,
        levels: [(CELL, space)].into(),
        cells: Box::new(OnlySpace),
        added: AddedInterest::default(),
    });
    // It checks a session that keeps its one cell.
    rig.mirror = None;
    rig.gather_players(1, &Player::config());
    // The host looks at a connection every 2 seconds, and sends less in steps.
    rig.run(16.0);
    let count = |rig: &Rig| {
        let stats = rig.players[0].client.stats();
        (rig.host.tick(), stats.commands, stats.held)
    };
    let every = rig.connection(0).map_or(0, |view| view.every);
    let before = count(&rig);
    rig.run(WATCHED_S);
    let after = count(&rig);
    let (ticks, commands) = (after.0 - before.0, after.1 - before.1);
    let ship = rig.world(CELL).and_then(|world| craft_in(world, vehicle));
    let seats = ship.and_then(|ship| ship.seats.as_ref());
    let sits = seats.is_some_and(|seats| seats.0[0].occupant.is_some());
    check(
        sits && every == 8 && commands * 100 >= ticks * 99,
        format!(
            "the host sends every {every} ticks; the client made {commands} commands in {ticks} ticks, and its clock stood still in {} frames",
            after.2 - before.2
        ),
    )
}

/// The probe group `vehicle network`.
///
/// The packets that are lost at 250 ms are single ones. When two or three in a row
/// are lost there, the commands of the driver come too late now and then, and the
/// vehicle is off by more than 25 cm for a moment (`docs/VEHICLES.md`).
pub fn probes() -> Checks {
    let line = |there_and_back_ms, jitter_ms, loss_percent, burst| Line {
        there_and_back_ms,
        jitter_ms,
        loss_percent,
        burst,
    };
    vec![
        (
            "a bike driven with 80 ms of delay",
            driven(Vehicle::Bike, &line(80, 5, 2, 2)),
        ),
        (
            "a bike driven with 150 ms of delay",
            driven(Vehicle::Bike, &line(150, 10, 5, 2)),
        ),
        (
            "a bike driven with 250 ms of delay",
            driven(Vehicle::Bike, &line(250, 15, 8, 1)),
        ),
        (
            "a ship flown with 150 ms of delay",
            driven(Vehicle::Ship, &line(150, 10, 5, 1)),
        ),
        (
            "a ship flown with 250 ms of delay",
            driven(Vehicle::Ship, &line(250, 15, 8, 1)),
        ),
        (
            "a ship that flies by itself with 250 ms of delay",
            driven(Vehicle::Ordered, &line(250, 15, 8, 1)),
        ),
        ("a player in a ship that does not move", rests()),
    ]
}
