//! Checks of the way back into a pod or a ship at a port of a station that leads into an area.
//!
//! Two players fly a boarding pod each and dock at the two ports of a station. Both ports lead into
//! the same hall. The first player plays on the computer of the host, and the second one joined
//! over a bad connection. They get out, and the host tells their computers which pods are at the
//! ports. Each of them takes the seat that the key offers and flies away. Before they get out, they
//! look through the ports of their pods.
//!
//! [`Rig`] compares every snapshot that the two computers rebuild with the host's own world, and it
//! repeats the whole recording.

use std::collections::BTreeMap;
use std::sync::Arc;

use collision::{BoxWorld, UNIT};
use net::netem::Conditions;
use net::session::cells_client::PortNews;
use net::session::cells_msg::CellNotice;
use net::session::msg::Message;
use sim::action::Action;
use sim::interest::{AddedInterest, Doors};
use sim::probe::{Checks, check};
use sim::{
    Command, CraftAtPort, Level, PortEntry, Seat, Snapshot, TickInput, Universe, UniverseHead,
    buttons, port_in_area,
};
use sim_core::universe::{CellFrame, FrameMotion, PortalSpec};
use sim_core::{CellId, CraftPos, DetQuat, InternId, Medium, PartInstanceId, SimId};
use sim_world::craft::{Contact, RigidState, vehicle_buttons};
use space_api::UniverseCatalog;
use universe_host::probes::rig::{Begun, Rig, Saved};
use vehicle_api::VehicleCatalog;

use crate::boarding::stand_at;
use crate::crew::{Crew, Doing, Goal, StandUp, Walk, craft_in, line, through, to};
use crate::docks::{AIRLOCK, DOCK_FRONT, FLOOR_M, level_of, port_of};
use crate::far_ships::{secrets, snapshots};
use crate::pods::POD;
use crate::ports::{COLLAR, HALL, SITE, STATION, TEXT, Waypoint, area};
use crate::traffic::catalogs;
use crate::travel::{GUEST, PILOT, Trip, id};
use crate::travellers::Planet;
use crate::{BIKE, CELL as SPACE, COURIER, TICKS_A_SECOND, holding, length};

const BOARDING_POD: &str = "kjk.vehicles:vehicle/boarding_pod";

const PLAYERS: usize = 2;

/// The port at the other end of the station.
const DOCK_REAR: u8 = 1;

/// The records of the checks with a second port that leads into the hall.
const REAR_PORT: &str = r#"
[[records]]
record = "probe.trade:port/rear"
[records.fields]
station = "kjk.space:station/halvane_waystation"
hardpoint = "dock_rear"
site = "probe.trade:site/hall"
door = "wp_rear"
"#;

/// The airlocks of the hall. The first player comes out at the first one.
const AIRLOCKS: [Waypoint<'static>; PLAYERS] = [
    ("wp_airlock", [10.0, 5.0], 90.0),
    ("wp_rear", [30.0, 5.0], 90.0),
];

/// Another area behind a door of the hall.
const ANNEX: CellId = CellId(24);

/// Where the door is in the hall, in metres. The annex begins there.
const DOOR: [f32; 2] = [20.0, 20.0];

/// So far from the door nobody needs the hall any more, in metres of the annex.
const FAR_IN_ANNEX: f32 = 45.0;

/// The players stay away from their pods for longer than the host keeps a cell that nobody needs.
const AWAY_S: f64 = 14.0;

/// A player who leaves a pod or takes a seat waits at most this long, in seconds.
const PATIENCE_S: f64 = 20.0;

/// The hall with both airlocks.
fn hall(space: &Level) -> Level {
    area(space, "hall", &AIRLOCKS)
}

fn annex(space: &Level) -> Level {
    let floor = BoxWorld::floor(1_000.0, 0.0, 1.0);
    level_of("annex", floor, space.vehicles()).with_universe(Arc::clone(space.universe()))
}

/// The door between the hall and the annex, which is open.
fn door() -> PortalSpec {
    let units = |at: [f32; 3]| at.map(|metres| metres / UNIT);
    let [x, y] = DOOR;
    PortalSpec {
        id: 1,
        cell_a: HALL,
        cell_b: ANNEX,
        a_to_b_min_units: units([x - 3.0, y + 0.1, -1.0]),
        a_to_b_max_units: units([x + 3.0, y + 1.1, 3.0]),
        b_to_a_min_units: units([-3.0, -1.1, -1.0]),
        b_to_a_max_units: units([3.0, -0.1, 3.0]),
        band_half_depth_units: 160.0,
        open: true,
    }
}

/// What the game has besides open space.
fn areas(space: &Level) -> Box<Planet> {
    let mut frame = CellFrame::root(ANNEX);
    let [x, y] = DOOR.map(|metres| (metres * 1_000.0) as i64);
    frame.origin_mm = [x, y, 0];
    let cells = BTreeMap::from([
        (HALL, (CellFrame::root(HALL), hall(space))),
        (ANNEX, (frame, annex(space))),
    ]);
    Planet::new(cells, [(SITE, HALL)])
}

/// What happens while the players are in the hall.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stay {
    /// They only wait.
    Waits,
    /// The game is saved and loaded.
    Loads,
    /// They go to another area for a while, so that nobody needs the hall and open space.
    GoesAway,
}

/// The two players with their pods.
struct Party {
    crew: Crew,
    pods: [SimId; PLAYERS],
    space: Level,
    hall: Level,
}

impl Trip {
    /// Puts the second player beside the seat `nth` of `craft`, and the player sits down in it.
    fn guest_sits_in(&mut self, craft: SimId, nth: u8) -> Result<(), String> {
        let universe = &mut self.drive.universe;
        let body = (universe.craft(craft).and_then(|craft| craft.body)).ok_or("no craft")?;
        let catalog = self.drive.level.vehicles();
        let vehicle = catalog.vehicle(body.class).ok_or("an unknown vehicle")?;
        let seat = vehicle.seats.get(usize::from(nth)).ok_or("no such seat")?;
        let [at, way] = [
            body.body.pos.metres_f32(),
            body.body.rot.turn_f32(seat.record.at),
        ];
        let place = std::array::from_fn(|axis| at[axis] + way[axis]);
        stand_at(&mut self.drive, GUEST, (SPACE, place))?;
        let mut input = TickInput::default();
        let (vehicle, seat) = (craft, nth);
        input.act(GUEST, Action::EnterSeat { vehicle, seat });
        self.tick(&input)?;
        let craft = self.drive.universe.craft(craft).ok_or("no craft")?;
        let taken = craft
            .seats
            .and_then(|seats| seats.0[usize::from(nth)].occupant);
        taken
            .map(drop)
            .ok_or_else(|| "the second player has no seat".into())
    }

    /// The universe puts the station into space when it looks at its cells the next time.
    fn waits_for_station(&mut self) -> Result<(), String> {
        self.until(Command::default(), 5.0, |trip| {
            Ok(trip.drive.universe.station_craft(id(STATION)).is_some())
        })
    }

    /// The players `seats` press the use key. They leave their seats and stand in the rooms of
    /// their ship. Whoever just sat down let go of the key before that.
    fn stand_up(&mut self, seats: &[Seat]) -> Result<(), String> {
        for buttons in [0, buttons::USE] {
            let mut input = TickInput::default();
            for seat in seats {
                let command = Command {
                    buttons,
                    ..Command::default()
                };
                input.insert(*seat, command);
            }
            self.tick(&input)?;
        }
        self.fly(Command::default(), 0.2)?;
        let home = |seat: &Seat| self.drive.universe.seat_cell(*seat);
        match seats.iter().find(|seat| home(seat) == Some(SPACE)) {
            None => Ok(()),
            Some(seat) => Err(format!("{seat:?} does not stand up")),
        }
    }

    /// Both pilots press the key for the ports in the same tick.
    fn both_dock(&mut self) -> Result<(), String> {
        let mut input = TickInput::default();
        for seat in [PILOT, GUEST] {
            input.insert(seat, holding(Command::default(), vehicle_buttons::DOCK));
        }
        self.tick(&input).map(drop)
    }

    pub(crate) fn contact(&mut self, craft: SimId) -> Option<Contact> {
        Some(self.drive.universe.craft(craft)?.body?.contact)
    }

    /// The crafts of the record `class` in open space.
    fn crafts_of(&mut self, class: &str) -> Vec<SimId> {
        let Some(space) = self.drive.universe.cell_mut(SPACE) else {
            return Vec::new();
        };
        let space = space.snapshot();
        let is_one = |craft: &sim_world::craft::CraftState| {
            craft.body.is_some_and(|body| body.class == id(class))
        };
        (space.crafts.iter())
            .filter(|(_, craft)| is_one(craft))
            .map(|(craft, _)| *craft)
            .collect()
    }
}

/// Two players in their pods at the two ports, in a session.
fn gather() -> Result<Party, String> {
    let text = [TEXT, REAR_PORT].concat();
    let place = (STATION, [400.0, 0.0, 0.0]);
    let mut trip = Trip::flies_a(BOARDING_POD, catalogs(&text)?, place, |level| level)?;
    let first = trip.ship;
    let beside = trip
        .drive
        .universe
        .craft(first)
        .and_then(|craft| craft.body);
    let mut at = beside.ok_or("no pod")?.body.pos.metres_f32();
    at[1] -= 20.0;
    let pod = BOARDING_POD;
    let second = crate::guns::put_as(&mut trip.drive, pod, at, (0.0, [0.0; 3]), |_| {})?;
    trip.guest_sits_in(second, 0)?;
    trip.waits_for_station()?;
    let station = trip.puts_before(first, (STATION, DOCK_FRONT), (COLLAR, 180.0))?;
    trip.puts_before(second, (STATION, DOCK_REAR), (COLLAR, 0.0))?;
    trip.both_dock()?;
    let docked = [trip.contact(first), trip.contact(second)];
    if docked != [DOCK_FRONT, DOCK_REAR].map(|port| Some(Contact::Docked(station, port))) {
        return Err(format!("the pods are not at the ports: {docked:?}"));
    }
    trip.until(Command::default(), PATIENCE_S as f32, |trip| {
        Ok(trip.drive.universe.wanted_sites() == [id(SITE)])
    })?;
    let space = trip.drive.level.clone();
    let mut universe = trip.drive.universe;
    universe
        .add_portal(door())
        .map_err(|error| error.to_string())?;
    universe.set_portals_wait(true);
    let levels = BTreeMap::from([
        (SPACE, space.clone()),
        (HALL, hall(&space)),
        (ANNEX, annex(&space)),
    ]);
    let mut rig = Rig::begin(Begun {
        seats: PLAYERS as u8,
        link: Conditions::default(),
        universe,
        levels: levels.clone(),
        cells: areas(&space),
        added: AddedInterest::default(),
    });
    // The first player is at the computer of the host.
    rig.gather(1);
    rig.link = line();
    rig.gather(1);
    let catalog = Arc::clone(space.vehicles());
    let mut crew = Crew::over(rig, catalog, levels.clone(), first);
    crew.station = station;
    Ok(Party {
        crew,
        pods: [first, second],
        hall: levels[&HALL].clone(),
        space,
    })
}

impl Party {
    fn rig(&mut self) -> &mut Rig {
        &mut self.crew.rig
    }

    /// The crafts at the ports, as the computer of the player `nth` knows them.
    fn ports(&self, nth: usize) -> &[CraftAtPort] {
        self.crew.rig.guests[nth].client.ports()
    }

    /// What the key offers to the player `nth`: the free seat of the nearest craft at a port that
    /// the character reaches. It is worked out only from what the player's computer knows.
    fn offered(&self, nth: usize) -> Option<(SimId, u8)> {
        let own = self.crew.own(nth).filter(|own| own.cell == HALL)?;
        let near = self.ports(nth).iter().filter_map(|told| {
            let entry = told.entry?;
            let port = port_in_area(&self.hall, entry.port)?.pos.metres_f32();
            let away = length(std::array::from_fn(|axis| port[axis] - own.at[axis]));
            let is_near = away <= rules::vehicles::seats::REACH_M;
            is_near.then_some((away, told.craft, entry.seat))
        });
        let nearest = near.min_by(|one, other| one.0.total_cmp(&other.0));
        nearest.map(|(_, craft, seat)| (craft, seat))
    }

    /// Both players leave their pods. The answer is how long it took until both are in the hall.
    fn get_out(&mut self) -> Result<f64, String> {
        let mut each: [StandUp; PLAYERS] = std::array::from_fn(|nth| StandUp::into(nth, HALL));
        self.crew.play("getting out", PATIENCE_S, |crew| {
            Ok(std::array::from_fn::<Doing, PLAYERS, _>(|nth| {
                each[nth].next(crew)
            }))
        })
    }

    /// Waits until the key offers the own pod to each player. The answer is how long it took.
    fn wait_for_offers(&mut self) -> Result<f64, String> {
        let mut waited = 0.0;
        while (0..PLAYERS).any(|nth| self.offered(nth) != Some((self.pods[nth], 0))) {
            if waited > PATIENCE_S {
                let offered = [self.offered(0), self.offered(1)];
                let ports = [self.ports(0), self.ports(1)];
                return Err(format!(
                    "the key offers {offered:?} to the two players and not their pods {:?}. Their computers know {ports:?}",
                    self.pods
                ));
            }
            self.rig().run(0.1);
            waited += 0.1;
        }
        Ok(waited)
    }

    /// The player `nth` takes the seat that the key offers. The answer is how long it took.
    fn sits_down(&mut self, nth: usize) -> Result<f64, String> {
        let (vehicle, seat) = self.offered(nth).ok_or("the key offers no seat")?;
        let action = Action::EnterSeat { vehicle, seat };
        self.rig().guests[nth].client.act(action);
        let sits = self
            .rig()
            .until(PATIENCE_S, |rig| rig.home(nth as u8) == Some(SPACE));
        sits.ok_or_else(|| format!("the player {nth} does not get into the pod"))
    }

    /// Both players go through the door and so far away that nobody needs the hall. After a while
    /// they come back to their airlocks. The answer is whether the host stored the hall and open
    /// space in between.
    fn go_away(&mut self) -> Result<bool, String> {
        // They go through the door side by side.
        let side = |nth: usize| if nth == 0 { -1.5 } else { 1.5 };
        let walk = |party: &mut Self, what: &str, goals: [[Goal; 3]; PLAYERS]| {
            let mut each: [Walk; PLAYERS] = std::array::from_fn(|nth| Walk::of(nth, &goals[nth]));
            party.crew.play(what, 60.0, |crew| {
                Ok(std::array::from_fn::<Doing, PLAYERS, _>(|nth| {
                    each[nth].next(crew)
                }))
            })
        };
        let out = std::array::from_fn(|nth| {
            let x = side(nth);
            [
                to([DOOR[0] + x, DOOR[1] - 3.0]),
                through([DOOR[0] + x, DOOR[1] + 3.0], ANNEX),
                to([x, FAR_IN_ANNEX]),
            ]
        });
        walk(self, "the way to the annex", out)?;
        self.rig().run(AWAY_S);
        let active = self.crew.rig.host.active().clone();
        let is_stored = !active.contains(&HALL) && !active.contains(&SPACE);
        let back = std::array::from_fn(|nth| {
            let x = side(nth);
            let [at_x, at_y] = AIRLOCKS[nth].1;
            [
                to([x, 3.0]),
                through([x, -3.0], HALL),
                to([at_x, at_y + 1.0]),
            ]
        });
        walk(self, "the way back from the annex", back)?;
        Ok(is_stored)
    }

    /// The game is saved, and everybody loads it.
    fn save_and_load(&mut self) -> Result<(), String> {
        let bytes = self.rig().change(|universe| universe.to_head().encode());
        self.rig().run(1.0);
        self.rig().begin_install();
        self.rig().run(0.5);
        let mut head = UniverseHead::decode(&bytes).map_err(|error| error.to_string())?;
        // A session loads the area with the players first, as a campaign does.
        head.primary_cell = HALL;
        let levels = BTreeMap::from([
            (SPACE, self.space.clone()),
            (HALL, self.hall.clone()),
            (ANNEX, annex(&self.space)),
        ]);
        let cells = areas(&self.space);
        self.rig().load(Saved {
            head,
            area: None,
            levels,
            cells,
            added: AddedInterest::default(),
        });
        let plays = |rig: &Rig| {
            let mut guests = rig.guests.iter();
            guests.all(|guest| guest.client.switched && guest.client.plays())
        };
        self.rig()
            .wait_for("everybody plays the loaded game", plays);
        Ok(())
    }

    /// Both pilots leave the ports and fly away. The answer is how long it took until both are
    /// 60 m away from the port.
    fn fly_away(&mut self) -> Result<f64, String> {
        let (pods, station) = (self.pods, self.crew.station);
        let mut frame = 0_u32;
        self.crew.play("flying away", 30.0, |crew| {
            frame += 1;
            let each = |nth: usize| -> Result<Doing, String> {
                let body = |craft| craft_in(crew.sees(nth, SPACE)?, craft)?.body;
                let Some((own, hub)) = body(pods[nth]).zip(body(station)) else {
                    return Ok(Doing::default());
                };
                if own.contact != Contact::Free {
                    let press = holding(Command::default(), vehicle_buttons::DOCK);
                    return Ok(match frame % 150 == 1 {
                        true => Doing::steers(press),
                        false => Doing::default(),
                    });
                }
                let port = [DOCK_FRONT, DOCK_REAR][nth];
                let [(own, _), (theirs, _)] = [
                    port_of(&crew.catalog, &own, COLLAR)?,
                    port_of(&crew.catalog, &hub, port)?,
                ];
                let far = length(std::array::from_fn(|axis| {
                    (own[axis] - theirs[axis]) as f32
                }));
                if far > 60.0 {
                    return Ok(Doing::done());
                }
                // The nose looks at the station.
                Ok(Doing::steers(Command {
                    forward: -127,
                    ..Command::default()
                }))
            };
            Ok([each(0)?, each(1)?])
        })
    }
}

/// Before anybody gets out of a pod, the computer of each player has the hall and knows where the
/// port of the own pod leads.
fn look_out() -> Result<String, String> {
    let mut party = gather()?;
    let pods = party.pods;
    let sees = |rig: &Rig, nth: usize| {
        let mut told = rig.guests[nth].client.ports().iter();
        let own = told.find(|told| told.craft == pods[nth])?.looks_out()?;
        rig.is_live(nth as u8, own.cell).then_some(own)
    };
    let took = party.rig().until(PATIENCE_S, |rig| {
        (0..PLAYERS).all(|nth| sees(rig, nth).is_some())
    });
    let took = took.ok_or("the players see nothing through the ports of their pods")?;
    let pod = party.space.vehicles().vehicle(id(BOARDING_POD));
    let collar = pod.and_then(|pod| pod.dock(COLLAR)).ok_or("no port")?;
    let mut most = 0.0_f32;
    for (nth, (_, [x, y], _)) in AIRLOCKS.iter().enumerate() {
        let opening = sees(&party.crew.rig, nth).ok_or("the way is gone again")?;
        // A place on the floor of the hall, 2 m in front of the airlock.
        let seen = opening.way.apply_metres([*x, y + 2.0, 0.0]);
        let [ahead, side, up] = collar.at.pos.metres_f32();
        let wanted = [ahead + 2.0, side, up - collar.half[2]];
        most = most.max(length(std::array::from_fn(|axis| {
            seen[axis] - wanted[axis]
        })));
    }
    let judged = party.crew.rig.judge();
    check(
        most < 0.01 && judged.is_right(),
        format!(
            "both players look into the hall {took:.1} s after the pods have docked. Each sees the place in front of the own airlock at most {most:.4} m from where it has to be. Wrong: {:?} {:?}",
            judged.faults, judged.differ
        ),
    )
}

/// How many messages a player got about crafts at ports, and how many bytes they were in all.
fn told_of(news: &[PortNews]) -> (usize, usize) {
    (news.len(), news.iter().map(|news| news.bytes).sum())
}

/// Both players leave their pods, stay in the hall for a while, take the seats that the key offers
/// and fly away.
fn way_back(stay: Stay) -> Result<String, String> {
    let mut party = gather()?;
    let mut wrong: Vec<String> = Vec::new();
    let mut expect = |what: &str, is_so: bool| {
        if !is_so {
            wrong.push(what.to_string());
        }
    };
    let out_s = party.get_out()?;
    let offers_s = party.wait_for_offers()?;
    let is_stored = match stay {
        Stay::Waits => {
            party.rig().run(AWAY_S);
            false
        }
        Stay::Loads => {
            party.rig().run(AWAY_S);
            party.save_and_load()?;
            false
        }
        Stay::GoesAway => party.go_away()?,
    };
    // The computers of the players need nothing of open space while they are on foot.
    let has_space = (0..PLAYERS as u8).any(|seat| party.crew.rig.is_live(seat, SPACE));
    expect("the players on foot do not have open space", !has_space);
    expect(
        "the cells are stored only while nobody is near them",
        is_stored == (stay == Stay::GoesAway),
    );
    let again_s = party.wait_for_offers()?;
    let sat_s = [party.sits_down(1)?, 0.0];
    party.rig().run(1.0);
    let own = party.pods[0];
    let left =
        |party: &Party| -> Vec<SimId> { party.ports(0).iter().map(|told| told.craft).collect() };
    let full = party.crew.rig.world(SPACE).and_then(|world| {
        let seats = craft_in(world, party.pods[1])?.seats.clone()?;
        Some(seats.0[0].occupant.is_some())
    });
    expect(
        "the second player sits in the seat of the pilot",
        full == Some(true),
    );
    expect(
        "the own pod is still offered to the first player",
        party.offered(0) == Some((own, 0)),
    );
    expect(
        "the other pod has free seats, so it is still told",
        left(&party).len() == PLAYERS,
    );
    let sat_s = [party.sits_down(0)?, sat_s[0]];
    let away_s = party.fly_away()?;
    party.rig().run(1.0);
    let ticks = party.crew.rig.host.tick();
    let told: Vec<_> = (party.crew.rig.guests.iter())
        .map(|guest| told_of(&guest.client.port_news))
        .collect();
    let judged = party.crew.rig.judge();
    if !judged.is_right() {
        wrong.extend(judged.faults);
        wrong.extend(judged.differ);
    }
    let bytes = told.iter().map(|(messages, bytes)| {
        let a_tick = *bytes as f64 / ticks as f64;
        format!("{bytes} bytes in {messages} messages, which is {a_tick:.3} bytes for each tick")
    });
    let bytes: Vec<String> = bytes.collect();
    // Each time that a player comes into the hall and each time that a list changes.
    let is_little = told
        .iter()
        .all(|(messages, bytes)| *messages <= 12 && *bytes <= 2_500);
    check(
        wrong.is_empty() && is_little,
        format!(
            "the players were in the hall after {out_s:.1} s. The key offered them their pods {offers_s:.1} s later, and {again_s:.1} s after the end of their stay. They sat after {:.1} s and {:.1} s, and both were away from the station {away_s:.1} s later. The first player got {}, and the second one {}. Wrong: {wrong:?}",
            sat_s[0], sat_s[1], bytes[0], bytes[1]
        ),
    )
}

/// The list for a player in an area with a pod at a port, and what it takes to check the key.
pub struct AtThePort {
    /// The world of the area. The player stands where the port leads.
    pub area: Snapshot,
    pub level: Level,
    pub ports: Vec<CraftAtPort>,
    pub pod: SimId,
    pub who: Seat,
}

/// Somebody who has just left a pod through a port of a station.
pub fn at_the_port() -> Result<AtThePort, String> {
    let mut trip = in_hall(BOARDING_POD)?;
    let area = trip.drive.universe.cell_mut(HALL).ok_or("no hall")?;
    let (level, area) = (area.sim().level().clone(), area.snapshot());
    let mut ports = trip.drive.universe.crafts_at_ports();
    Ok(AtThePort {
        area,
        level,
        ports: ports.remove(&HALL).ok_or("the host tells nothing")?,
        pod: trip.ship,
        who: PILOT,
    })
}

/// A player who got out of the craft `pod` into the hall.
fn in_hall(pod: &str) -> Result<Trip, String> {
    let place = (STATION, [400.0, 0.0, 0.0]);
    let mut trip = Trip::flies_a(pod, catalogs(TEXT)?, place, |level| level)?;
    let station = trip.puts_before(trip.ship, (STATION, DOCK_FRONT), (COLLAR, 180.0))?;
    trip.docks(station)?;
    trip.opens_hall()?;
    match trip.gets_out()? {
        HALL => Ok(trip),
        other => Err(format!("the player is in {other:?} and not in the hall")),
    }
}

/// A player in the hall who asks for a seat of the pod at the port is sent the space around the
/// station. With the switch for the sensors, the pod is in it, and a ship that is too far away to
/// be seen from the port is not.
fn waits_without_sensors() -> Result<String, String> {
    let mut trip = in_hall(BOARDING_POD)?;
    let pod = trip.ship;
    let body = trip.drive.universe.craft(pod).and_then(|craft| craft.body);
    let mut at = body.ok_or("no pod")?.body.pos.metres_f32();
    at[2] += 6_000.0;
    let far = crate::guns::put_as(&mut trip.drive, COURIER, at, (0.0, [0.0; 3]), |_| {})?;
    trip.drive.universe.set_portals_wait(true);
    let mut input = TickInput::default();
    let vehicle = pod;
    input.act(PILOT, Action::EnterSeat { vehicle, seat: 0 });
    trip.tick(&input)?;
    let universe = &mut trip.drive.universe;
    let now = snapshots(universe);
    let home = universe.entity_cell(pod).ok_or("the pod is gone")?;
    let of = Doors::of(universe).interest(PILOT, &now, &AddedInterest::default());
    let is_sent = of.cells.iter().any(|has| has.cell == home);
    let is_near = universe.entity_cell(far) == Some(home);
    let hides = [false, true].map(|by_sensors| {
        let [hidden, _] = secrets(universe, &now, (PILOT, by_sensors));
        [pod, far].map(|ship| hidden.contains(&ship))
    });
    check(
        is_sent && is_near && hides == [[false; 2], [false, true]],
        format!(
            "the player on foot is sent the cell of the pod: {is_sent}. Whether the pod and the far ship are hidden, without the switch and with it: {hides:?}"
        ),
    )
}

/// A player in the hall, where a bike stands, asks for the seat of the pod at the port before the
/// player's computer has the space around the station. The player waits and hears no refusal, and
/// sits down as soon as the computer has that cell.
fn waits_in_silence() -> Result<String, String> {
    let mut trip = in_hall(BOARDING_POD)?;
    let pod = trip.ship;
    // An area without any vehicle never answers a wish for a seat, so a bike stands there too.
    let catalog = Arc::clone(trip.drive.level.vehicles());
    let bike = (catalog.vehicle(InternId::of(BIKE))).ok_or("there is no bike")?;
    let at = CraftPos::from_metres([3.0, 3.0, 1.0]).ok_or("too far")?;
    let body = RigidState::at(at, DetQuat::IDENTITY);
    let bike = catalog.new_craft(bike, body, Medium::Air, PartInstanceId::default);
    (trip.drive.universe.spawn_craft_in_cell(HALL, &bike)).ok_or("no number is left")?;
    trip.drive.universe.set_portals_wait(true);
    trip.heard.clear();
    let mut input = TickInput::default();
    // As the client of a session with several cells sends it.
    let wish = Action::EnterSeat {
        vehicle: pod,
        seat: 0,
    };
    let action = Box::new(wish);
    input.act(PILOT, Action::InCell { cell: HALL, action });
    trip.tick(&input)?;
    for _ in 0..TICKS_A_SECOND / 2 {
        trip.tick(&TickInput::default())?;
    }
    let heard = std::mem::take(&mut trip.heard);
    let waited = trip.drive.universe.seat_cell(PILOT) == Some(HALL);
    let cell = (trip.drive.universe.entity_cell(pod)).ok_or("the pod is gone")?;
    let mut input = TickInput::default();
    input.act(PILOT, Action::CellReady { cell, ready: true });
    trip.tick(&input)?;
    for _ in 0..TICKS_A_SECOND / 2 {
        trip.tick(&TickInput::default())?;
    }
    let sits = trip.drive.universe.seat_cell(PILOT) == Some(cell);
    check(
        waited && heard.is_empty() && sits,
        format!(
            "the player waited in the hall for half a second: {waited}, and heard {heard:?} meanwhile. The player sits in the pod after the computer has the cell: {sits}"
        ),
    )
}

/// The cell of the rooms inside of `craft`.
fn rooms_of(universe: &Universe, craft: SimId) -> Option<CellId> {
    let is_in = |frame: &CellFrame| matches!(frame.motion, FrameMotion::Anchored { entity, .. } if entity == craft);
    let mut frames = universe.frames().iter();
    frames
        .find(|(_, frame)| is_in(frame))
        .map(|(cell, _)| *cell)
}

/// An escape pod breaks up a while after its passenger left it. The host then tells the players
/// that it is gone.
fn pod_that_breaks_up() -> Result<String, String> {
    let mut trip = in_hall(POD)?;
    let pod = trip.ship;
    let first = trip.drive.universe.crafts_at_ports();
    let there = first
        .get(&HALL)
        .map(|told| told.iter().map(|told| told.craft).collect::<Vec<_>>());
    let mut input = TickInput::default();
    input.insert(PILOT, Command::default());
    let mut lasted = 0_u64;
    // The ship of the trip is gone at the end, so the trip cannot step it.
    while trip.drive.universe.craft(pod).is_some() && lasted < 30 * TICKS_A_SECOND {
        trip.drive.tick(&input);
        lasted += 1;
    }
    trip.drive.tick(&input);
    let after = trip.drive.universe.crafts_at_ports();
    check(
        there == Some(vec![pod]) && after.is_empty(),
        format!(
            "the host tells the players of the crafts {there:?}. The empty pod breaks up after {:.1} s, and then it tells them {after:?}",
            lasted as f64 / TICKS_A_SECOND as f64
        ),
    )
}

/// Everybody leaves a courier that is at a port, for longer than the host keeps a cell that nobody
/// needs. The way back into its rooms stays open.
fn everybody_leaves() -> Result<String, String> {
    let away_m = [400.0, 0.0, 0.0];
    let (drive, universe, courier) =
        Trip::begin_in_traffic(catalogs(TEXT)?, away_m, |level| level)?;
    let mut trip = Trip::over(drive, universe, (courier, STATION), true);
    trip.pilot_sits_down()?;
    trip.guest_sits_in(courier, 1)?;
    trip.is_steered()?;
    trip.waits_for_station()?;
    let station = trip.puts_before(courier, (STATION, DOCK_FRONT), (AIRLOCK, 90.0))?;
    trip.docks(station)?;
    trip.opens_hall()?;
    trip.stand_up(&[PILOT, GUEST])?;
    let [x, y] = AIRLOCKS[0].1;
    for (seat, aside) in [(PILOT, -2.0), (GUEST, 0.0)] {
        stand_at(&mut trip.drive, seat, (HALL, [x + aside, y + 4.0, 0.0]))?;
    }
    trip.fly(Command::default(), AWAY_S as f32)?;
    let doors = trip.doors();
    let (home, _) = trip.walks([x, y - 3.0])?;
    let rooms = rooms_of(&trip.drive.universe, courier);
    check(
        doors == 1 && Some(home) == rooms,
        format!(
            "{AWAY_S} s after everybody left the ship, {doors} way leads from the hall into it. The second player walks into the cell {} and the ship has the rooms {rooms:?}",
            home.0
        ),
    )
}

/// A player in the rooms of a station with a pod at a port that leads into an area. The host tells
/// that nobody gets into the pod from there, and the simulation says the same.
fn from_the_rooms() -> Result<String, String> {
    let place = (STATION, [400.0, 0.0, 0.0]);
    let mut trip = Trip::flies_a(BOARDING_POD, catalogs(TEXT)?, place, |level| level)?;
    let pod = trip.ship;
    let courier = *trip.crafts_of(COURIER).first().ok_or("no courier")?;
    trip.guest_sits_in(courier, 0)?;
    let station = trip.puts_before(pod, (STATION, DOCK_FRONT), (COLLAR, 180.0))?;
    trip.puts_before(courier, (STATION, DOCK_REAR), (AIRLOCK, 270.0))?;
    trip.both_dock()?;
    trip.until(Command::default(), 20.0, |trip| {
        Ok(trip.drive.universe.wanted_sites() == [id(SITE)])
    })?;
    trip.opens_hall()?;
    trip.fly(Command::default(), 2.0)?;
    let deck = rooms_of(&trip.drive.universe, station).ok_or("the station has no rooms")?;
    let told = trip.drive.universe.crafts_at_ports();
    let from_deck = told.get(&deck).cloned().unwrap_or_else(Vec::new);
    let from_hall = told.get(&HALL).cloned().unwrap_or_else(Vec::new);
    trip.stand_up(&[GUEST])?;
    stand_at(&mut trip.drive, GUEST, (deck, [0.0, 0.0, FLOOR_M]))?;
    let mut input = TickInput::default();
    input.act(
        GUEST,
        Action::EnterSeat {
            vehicle: pod,
            seat: 1,
        },
    );
    trip.tick(&input)?;
    trip.fly(Command::default(), 0.2)?;
    let stays = trip.drive.universe.seat_cell(GUEST) == Some(deck);
    let is_shut = from_deck
        == [CraftAtPort {
            craft: pod,
            entry: None,
            hatch: None,
        }];
    let entry = from_hall.first().and_then(|told| told.entry);
    check(
        is_shut && stays && from_hall.len() == 1 && entry.is_some_and(|entry| entry.seat == 1),
        format!(
            "in the rooms the host tells {from_deck:?}, and in the hall {from_hall:?}. Somebody in the rooms who asks for a seat of the pod stays there: {stays}"
        ),
    )
}

/// How long the message for a player is.
fn length_of(crafts: &[CraftAtPort]) -> usize {
    let notice = CellNotice {
        cell: HALL,
        epoch: 1,
        message: Box::new(Message::SeatPorts(crafts.to_vec())),
    };
    Message::CellNotice(notice).to_bytes().len()
}

/// The bytes of the message for crafts with usual numbers.
fn bytes() -> Result<String, String> {
    let craft = |nth: u32, has_entry: bool| CraftAtPort {
        craft: SimId(4_000 + nth),
        entry: has_entry.then(|| PortEntry {
            class: InternId::of(BOARDING_POD),
            port: InternId::of("probe.trade:port/front"),
            seat: 0,
        }),
        hatch: None,
    };
    let list = |count: u32, has_entry: bool| -> Vec<CraftAtPort> {
        (0..count).map(|nth| craft(nth, has_entry)).collect()
    };
    let area: Vec<usize> = [0, 1, 2, 8]
        .map(|count| length_of(&list(count, true)))
        .into();
    let rooms: Vec<usize> = [0, 1, 2, 8]
        .map(|count| length_of(&list(count, false)))
        .into();
    // The way through the port of a craft in which a player sits.
    let told = crate::hatches::at_the_port()?.told;
    let own = told.first().ok_or("the host tells of no pod")?;
    let looks_out = |count: u32| -> usize {
        let one = |nth| CraftAtPort {
            hatch: own.hatch.clone(),
            ..craft(nth, false)
        };
        length_of(&(0..count).map(one).collect::<Vec<_>>())
    };
    let ways: Vec<usize> = [0, 1, 2, 8].map(looks_out).into();
    let each = [&area, &rooms, &ways].map(|lengths| lengths[2] - lengths[1]);
    check(
        each[..2] == [19, 3] && each[2] <= 200 && area[0] == rooms[0] && area[0] <= 8,
        format!(
            "a message about 0, 1, 2 and 8 crafts has {area:?} bytes for a player in the area, {rooms:?} bytes for one in the rooms of the station and {ways:?} bytes for one in the cell with the crafts. Each craft is {}, {} and {} bytes of it",
            each[0], each[1], each[2]
        ),
    )
}

/// Every port of every station in `catalogs` that leads into an area. A boarding pod docks there,
/// and the host has to tell the players in the area everything that the key needs.
pub(crate) fn tells_every_port(
    catalogs: impl Fn() -> Result<(VehicleCatalog, UniverseCatalog), String>,
) -> Result<Vec<String>, String> {
    let (vehicles, universe) = catalogs()?;
    let mut told = Vec::new();
    for port in universe.ports() {
        let name = &port.name;
        let Some(site) = port.record.site.as_deref() else {
            continue;
        };
        let site = universe
            .site(id(site))
            .ok_or(format!("{name}: no such site"))?;
        let station = &port.record.station;
        let hull = universe
            .station(id(station))
            .and_then(|station| station.record.vehicle.clone());
        let hull = hull.ok_or(format!("{name}: {station} has no hull"))?;
        let vehicle = vehicles
            .vehicle(id(&hull))
            .ok_or(format!("{name}: no {hull}"))?;
        let mut points = vehicle.hardpoints.iter();
        let number = points.position(|point| point.name == port.record.hardpoint);
        let number = number.ok_or(format!("{name}: no hardpoint"))? as u8;
        let facing = vehicle
            .dock(number)
            .ok_or(format!("{name}: no dock"))?
            .out();
        let yaw = facing[1].atan2(facing[0]).to_degrees() as f32 + 180.0;
        // The pod begins outside of the hull, and in the same cell as the station.
        let ends = vehicle
            .record
            .hull
            .iter()
            .map(|hull| hull.at[0] + hull.half[0]);
        let away = [f64::from(ends.fold(0.0, f32::max)) + 400.0, 0.0, 0.0];
        let mut trip = Trip::flies_a(BOARDING_POD, catalogs()?, (station, away), |level| level)?;
        let pod = trip.ship;
        let hub = trip.puts_before(pod, (station, number), (COLLAR, yaw))?;
        // Some ports are open only when the story has a ship there.
        trip.drive.universe.change_kept(|campaign| {
            for story in &site.record.story_ships {
                let name = story.global.to_ascii_lowercase();
                campaign.scripts.numbers.insert(name, story.is);
            }
        });
        trip.fly(holding(Command::default(), vehicle_buttons::DOCK), 0.01)?;
        let contact = trip.contact(pod);
        if contact != Some(Contact::Docked(hub, number)) {
            return Err(format!(
                "{name}: the port does not catch a pod: {contact:?}"
            ));
        }
        trip.until(Command::default(), 20.0, |trip| {
            Ok(trip.drive.universe.wanted_sites() == [site.id])
        })?;
        let tag = port.record.door.as_deref().unwrap_or("wp_none");
        let level = area(&trip.drive.level, &site.area, &[(tag, [10.0, 5.0], 90.0)]);
        let config = sim::WorldConfig::one_seat();
        let universe = &mut trip.drive.universe;
        universe.activate_cell(HALL, CellFrame::root(HALL), level.clone(), config)?;
        trip.fly(Command::default(), 0.2)?;
        let all = trip.drive.universe.crafts_at_ports();
        let entry = PortEntry {
            class: id(BOARDING_POD),
            port: port.id,
            seat: 1,
        };
        let wanted = CraftAtPort {
            craft: pod,
            entry: Some(entry),
            hatch: None,
        };
        if all.get(&HALL).map(Vec::as_slice) != Some(std::slice::from_ref(&wanted)) {
            return Err(format!("{name}: the host tells {all:?} and not {wanted:?}"));
        }
        if port_in_area(&level, port.id).is_none() {
            return Err(format!(
                "{name}: the players' computers do not find the port"
            ));
        }
        told.push(name.clone());
    }
    Ok(told)
}

/// No station with a port into an area leaves out what the key needs. The same goes for the dock
/// ports of every ship with rooms.
fn nothing_is_left_out() -> Result<String, String> {
    let own = tells_every_port(|| catalogs(&[TEXT, REAR_PORT].concat()))?;
    let mut ships = 0;
    for catalog in crate::of_both_games()? {
        let catalog = Arc::new(catalog);
        let space = level_of("void", BoxWorld::new(), &catalog);
        for ship in catalog
            .vehicles()
            .filter(|ship| ship.inside_area().is_none())
        {
            let Some(rooms) = space.inside_of(id(&ship.name)) else {
                continue;
            };
            let missing: Vec<u8> = (ship.docks())
                .filter(|port| sim::port_inside(&rooms, ship, port).is_none())
                .map(|port| port.number)
                .collect();
            if !missing.is_empty() {
                return Err(format!(
                    "{}: the rooms lack the ports {missing:?}",
                    ship.name
                ));
            }
            ships += 1;
        }
    }
    check(
        own.len() == PLAYERS && ships > 0,
        format!(
            "the host tells everything about the ports {own:?}. All dock ports of {ships} ships with rooms have a place in them"
        ),
    )
}

pub fn probes() -> Checks {
    vec![
        (
            "two players get back into their pods at the two ports of an area",
            way_back(Stay::Waits),
        ),
        ("the same after a save and a load", way_back(Stay::Loads)),
        (
            "the same after a walk to another area and back",
            way_back(Stay::GoesAway),
        ),
        (
            "a ship that everybody has left stays open",
            everybody_leaves(),
        ),
        (
            "an escape pod that breaks up at a port",
            pod_that_breaks_up(),
        ),
        (
            "a pod at a port seen from the rooms of the station",
            from_the_rooms(),
        ),
        (
            "a player who waits for a seat knows only what is close",
            waits_without_sensors(),
        ),
        (
            "a player who waits for a seat hears no refusal",
            waits_in_silence(),
        ),
        ("the host tells of every port", nothing_is_left_out()),
        (
            "two players look out of their pods at the two ports of an area",
            look_out(),
        ),
        ("the bytes about crafts at ports", bytes()),
    ]
}
