//! The proof of a crew that travels. Six players in one ship land on Dantooine over a bad
//! connection. They walk down the ramp, and each of them goes to another place. One of them
//! loses the connection there and joins again. All six come back to the ship, and it takes
//! off with them.
//!
//! The players know only what their computers were sent. [`Rig`] compares every snapshot
//! that these rebuild with the host's own world, and it repeats the whole recording.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use collision::{BoxWorld, Solid, UNIT};
use net::probes::Probes;
use net::session::cells_msg::CellPlace;
use net::session::server::CellAbout;
use sim::action::{Action, Goal as Destination, TravelOrder};
use sim::interest::AddedInterest;
use sim::probe::{Checks, check};
use sim::{Level, Origin, Seat, TickInput, WorldConfig};
use sim_core::universe::{CellFrame, CellKind, GravityField, PortalSpec};
use sim_core::{CellId, InternId, Medium, SimId};
use sim_world::notice::Notice;
use sim_world::travel::{Refusal, Travel};
use universe_host::host::{CellChange, Cells, HostEvent, NewCell, Used};
use universe_host::probes::rig::{Begun, Rig};

use crate::boarding::stand_in;
use crate::crew::{Crew, Doing, FRAME_S, Goal, PILOT, StandUp, Walk, craft_in, line, through, to};
use crate::docks::{ABOARD, frame_of, level_of};
use crate::guns::put_as;
use crate::travel::{DANTOOINE, DANTOOINE_KM, FIELD, START_KM, Trip, id, level_for};
use crate::{CELL as SPACE, COURIER, Drive, soles};

const PLAYERS: usize = 6;

/// The most cells that the host steps: the field, the houses, the inside of the ship, and
/// what is left of open space.
const MOST_CELLS: u16 = 12;

/// A cell that no player uses is stored after so many ticks.
const UNUSED: u64 = 250;

const SITE: &str = "probe.lane:site/field";

/// Where the origin of the field is in the universe, in millimetres.
const FIELD_ORIGIN: [i64; 3] = [3_000_000, 0, 0];

/// Beside the field are five houses in a row. The first number is where their doors are
/// along X, and the others are how far the first house is along Y and how far they are
/// apart, all in metres of the field.
const DOORS_X: f32 = -90.0;
const FIRST_Y: f32 = 40.0;
const APART_Y: f32 = 12.0;
const HOUSES: usize = PLAYERS - 1;

/// Where each player stands in the ship.
const PLACES_ABOARD: [[f32; 2]; PLAYERS] = [
    [6.0, 0.6],
    [5.0, -0.8],
    [-1.0, 0.8],
    [-3.0, -0.8],
    [-5.0, 0.8],
    [-7.0, -0.8],
];

/// In front of the door that leads to the ramp, inside of the ship, and a place that nobody
/// reaches, because it is behind the ramp.
const AT_DOOR: [f32; 2] = [3.0, 0.8];
const THROUGH_DOOR: [f32; 2] = [3.0, 4.1];

/// The ship lands at -60, 60 and looks to the left of the field's X axis. So its ramp is at
/// -64.2, 63. The places are in front of the ramp and in the hull behind it.
const BESIDE_RAMP: [f32; 2] = [-68.0, 63.0];
const UP_THE_RAMP: [f32; 2] = [-63.4, 63.0];

/// The player who does not go into a house walks here.
const LOOKOUT: [f32; 2] = [-75.0, 25.0];

/// The players go through a doorway one after the other, so many seconds apart. Those who
/// stand near the door go first.
const TURN_S: f64 = 2.0;
const ORDER: [usize; PLAYERS] = [2, 3, 1, 4, 5, PILOT];

/// The player who loses the connection.
const LOST: usize = PLAYERS - 1;

const fn house(nth: usize) -> CellId {
    CellId(FIELD.0 + 1 + nth as u32)
}

fn door_y(nth: usize) -> f32 {
    FIRST_Y + APART_Y * nth as f32
}

/// Where a player goes: the place in the field and the cell behind it.
fn place_of(player: usize) -> CellId {
    match player {
        PILOT => FIELD,
        other => house(other - 1),
    }
}

fn frame_for(cell: CellId, ship: SimId) -> CellFrame {
    let mut frame = CellFrame::root(cell);
    frame.origin_mm = FIELD_ORIGIN;
    match cell {
        ABOARD => return frame_of(ABOARD, ship),
        FIELD => {}
        other => {
            let nth = (other.0 - house(0).0) as usize;
            frame.origin_mm[0] += (DOORS_X * 1_000.0) as i64;
            frame.origin_mm[1] += (door_y(nth) * 1_000.0) as i64;
        }
    }
    frame
}

/// A room behind a door. The door is in the middle of its frame.
fn room(nth: usize, space: &Level) -> Level {
    let floor = Solid::level([-12.0, -5.0, -1.0], [3.0, 5.0, 0.0]);
    let level = level_of(
        &format!("house {nth}"),
        BoxWorld::new().with(floor),
        space.vehicles(),
    );
    level.with_universe(Arc::clone(space.universe()))
}

/// The door of a house, which is open. The field is on its right side.
fn door(nth: usize) -> PortalSpec {
    let y = door_y(nth);
    let units = |at: [f32; 3]| at.map(|metres| metres / UNIT);
    PortalSpec {
        id: 1 + nth as u32,
        cell_a: FIELD,
        cell_b: house(nth),
        a_to_b_min_units: units([DOORS_X - 1.1, y - 2.0, -1.0]),
        a_to_b_max_units: units([DOORS_X - 0.1, y + 2.0, 3.0]),
        b_to_a_min_units: units([0.1, -2.0, -1.0]),
        b_to_a_max_units: units([1.1, 2.0, 3.0]),
        band_half_depth_units: 160.0,
        open: true,
    }
}

/// The cells of a game besides open space. A cell runs while a player needs it, or while a ship
/// wants to come to its site.
pub(crate) struct Planet {
    cells: BTreeMap<CellId, (CellFrame, Level)>,
    /// The cells that are the areas of sites.
    sites: BTreeMap<InternId, CellId>,
    /// The cells of the sites that a ship waits for.
    wanted: BTreeSet<CellId>,
    /// Since when no player uses a cell that runs.
    unused: BTreeMap<CellId, u64>,
}

impl Planet {
    pub(crate) fn new<const SITES: usize>(
        cells: BTreeMap<CellId, (CellFrame, Level)>,
        sites: [(&str, CellId); SITES],
    ) -> Box<Self> {
        Box::new(Self {
            cells,
            sites: sites.map(|(site, cell)| (id(site), cell)).into(),
            wanted: BTreeSet::new(),
            unused: BTreeMap::new(),
        })
    }
}

impl Cells for Planet {
    fn about(&mut self, cell: CellId) -> Option<CellAbout> {
        let place = match cell {
            SPACE => CellPlace::Space { like: None },
            other => CellPlace::Record(self.cells.get(&other)?.1.name().into()),
        };
        Some(CellAbout { place, level: None })
    }

    fn choose(
        &mut self,
        tick: u64,
        used: &BTreeMap<CellId, Used>,
        active: &BTreeSet<CellId>,
    ) -> Vec<CellChange> {
        let wanted = std::mem::take(&mut self.wanted);
        let needed: BTreeSet<CellId> = used.keys().copied().chain(wanted).collect();
        let mut changes: Vec<CellChange> = (needed.difference(active))
            .filter_map(|cell| {
                let (frame, level) = self.cells.get(cell)?;
                Some(CellChange::Activate(Box::new(NewCell {
                    cell: *cell,
                    frame: *frame,
                    level: level.clone(),
                    config: WorldConfig::one_seat(),
                    digest: level.id().digest,
                })))
            })
            .collect();
        (self.unused).retain(|cell, _| active.contains(cell) && !needed.contains(cell));
        for cell in active.difference(&needed) {
            if !self.cells.contains_key(cell) {
                continue;
            }
            let since = *self.unused.entry(*cell).or_insert(tick);
            if tick - since >= UNUSED {
                changes.push(CellChange::Store(*cell));
            }
        }
        changes
    }

    fn sites_wanted(&mut self, sites: &[(InternId, String)]) -> Vec<String> {
        let wanted = sites.iter().filter_map(|(site, _)| self.sites.get(site));
        self.wanted = wanted.copied().collect();
        let missing = sites
            .iter()
            .filter(|(site, _)| !self.sites.contains_key(site));
        missing.map(|(_, area)| area.clone()).collect()
    }

    fn failed(&mut self, cell: CellId, _: &str) {
        self.cells.remove(&cell);
    }
}

/// Six players in a ship above Dantooine. The first one flies it. The host can load the areas of
/// `sites`.
fn gather<const SITES: usize>(sites: [(&str, CellId); SITES]) -> Result<Crew, String> {
    let void = Trip::area("void", BoxWorld::new())?;
    let mut frame = CellFrame::root(SPACE).of_kind(CellKind::Space);
    (frame.gravity, frame.medium) = (GravityField::ZeroG, Medium::Vacuum);
    frame.origin_mm[0] = ((DANTOOINE_KM + START_KM) * 1.0e6) as i64;
    let mut drive = Drive::among_cells(MOST_CELLS, void.clone(), frame, PLAYERS as u8)?;
    let from = soles(&drive.character()?);
    let at = [from[0] - 6.5, from[1] - 0.6, from[2] + 1.0];
    let ship = put_as(&mut drive, COURIER, at, (0.0, [0.0; 3]), |_| {})?;
    drive.craft = ship;
    drive.universe.set_space_lives(true);
    (drive.universe).set_home_in_space(Some(Origin::At(id(DANTOOINE))));

    let mut cells = BTreeMap::new();
    for cell in [ABOARD, FIELD].into_iter().chain((0..HOUSES).map(house)) {
        let level = match cell {
            ABOARD | FIELD => level_for(cell, &void),
            other => room((other.0 - house(0).0) as usize, &void),
        };
        cells.insert(cell, (frame_for(cell, ship), level));
    }
    for nth in 0..HOUSES {
        (drive.universe.add_portal(door(nth))).map_err(|error| error.to_string())?;
    }
    let (frame, inside) = cells[&ABOARD].clone();
    (drive.universe).activate_cell(ABOARD, frame, inside, WorldConfig::one_seat())?;
    for (nth, place) in PLACES_ABOARD.iter().enumerate() {
        stand_in(&mut drive, Seat(nth as u8), *place)?;
    }
    let mut input = TickInput::default();
    let (vehicle, seat) = (ship, 0);
    input.act(Seat(PILOT as u8), Action::EnterSeat { vehicle, seat });
    drive.tick(&input);
    if drive.universe.seat_cell(Seat(PILOT as u8)) != Some(SPACE) {
        return Err("the pilot has no seat".into());
    }
    // From now on nobody goes to a cell that their computer does not have yet.
    drive.universe.set_portals_wait(true);

    let mut levels: BTreeMap<CellId, Level> = (cells.iter())
        .map(|(cell, (_, level))| (*cell, level.clone()))
        .collect();
    levels.insert(SPACE, void.clone());
    let catalog = Arc::clone(void.vehicles());
    let mut rig = Rig::begin(Begun {
        seats: PLAYERS as u8,
        link: line(),
        universe: drive.universe,
        levels: levels.clone(),
        cells: Planet::new(cells, sites),
        added: AddedInterest::default(),
    });
    rig.gather(PLAYERS);
    rig.wait_for("everybody has the ship", |rig| {
        (0..PLAYERS as u8).all(|seat| rig.is_live(seat, ABOARD))
    });
    Ok(Crew::over(rig, catalog, levels, ship))
}

/// Everybody goes over `goals`, one after the other. The answer is how many seconds it took.
fn walk(crew: &mut Crew, what: &str, goals: impl Fn(usize) -> Vec<Goal>) -> Result<f64, String> {
    let mut walks: Vec<Walk> = (0..PLAYERS).map(|nth| Walk::of(nth, &goals(nth))).collect();
    let mut frame = 0_u32;
    crew.play(what, 120.0, |crew| {
        frame += 1;
        let now = f64::from(frame) * FRAME_S;
        Ok::<[Doing; PLAYERS], String>(std::array::from_fn(|nth| {
            let turn = ORDER.iter().position(|one| *one == nth).unwrap_or(0);
            match now < turn as f64 * TURN_S {
                true => Doing::default(),
                false => walks[nth].next(crew),
            }
        }))
    })
}

/// The pilot gives an order, and the others wait until the ship has done it: it is in one of
/// the cells that `is_there` names, and it is on no journey any more.
fn travels(
    crew: &mut Crew,
    what: &str,
    goal: Destination,
    is_there: impl Fn(CellId) -> bool,
) -> Result<f64, String> {
    let mut asks = Some(Action::OrderTravel(TravelOrder::Go(goal)));
    let mut began = false;
    crew.play(what, 60.0, |crew| {
        let home = crew.rig.home(PILOT as u8);
        let ship = home.and_then(|home| craft_in(crew.rig.world(home)?, crew.ship));
        let travel: Option<Travel> = ship.and_then(|ship| ship.travel);
        began |= travel.is_some();
        let is_done = began && travel.is_none() && home.is_some_and(&is_there);
        let asks = asks.take();
        Ok::<[Doing; PLAYERS], String>(std::array::from_fn(|nth| Doing {
            asks: asks.clone().filter(|_| nth == PILOT),
            is_done,
            ..Doing::default()
        }))
    })
}

/// The cells in which the players are, by the host's world.
fn homes(crew: &Crew) -> [Option<CellId>; PLAYERS] {
    std::array::from_fn(|nth| crew.rig.home(nth as u8))
}

fn plays() -> Result<String, String> {
    let mut crew = gather([(SITE, FIELD)])?;
    let mut wrong: Vec<String> = Vec::new();
    let mut expect = |what: &str, is_so: bool| {
        if !is_so {
            wrong.push(what.to_string());
        }
    };
    let landing = Destination::Land(id(SITE));
    let landed_s = travels(&mut crew, "the landing", landing, |home| home == FIELD)?;
    let mut stand_up = StandUp::of(PILOT);
    crew.play("standing up", 20.0, |crew| {
        let is_up = crew.own(PILOT).is_some_and(|own| own.cell == ABOARD);
        let mut doing: [Doing; PLAYERS] = std::array::from_fn(|_| Doing {
            is_done: is_up,
            ..Doing::default()
        });
        doing[PILOT] = stand_up.next(crew);
        Ok(doing)
    })?;

    // Everybody walks down the ramp and to a place of their own.
    let out_s = walk(&mut crew, "the way out", |nth| {
        let mut goals = vec![
            to(AT_DOOR),
            through(THROUGH_DOOR, FIELD),
            to([BESIDE_RAMP[0] - 1.5 * nth as f32, BESIDE_RAMP[1]]),
        ];
        match nth {
            PILOT => goals.push(to(LOOKOUT)),
            other => {
                let y = door_y(other - 1);
                goals.push(to([DOORS_X + 4.0, y]));
                goals.push(through([DOORS_X - 3.0, y], house(other - 1)));
                goals.push(to([-7.0, 0.0]));
            }
        }
        goals
    })?;
    let apart = homes(&crew);
    let wanted: [Option<CellId>; PLAYERS] = std::array::from_fn(|nth| Some(place_of(nth)));
    expect("the players are not at their six places", apart == wanted);
    let running = crew.rig.host.active().len();

    // One of them is gone for longer than the host keeps a cell that nobody uses.
    let seat = LOST as u8;
    crew.rig.guests[LOST].line.cut = true;
    (crew.rig).wait_for("the lost player is gone", |rig| {
        rig.connection(seat).is_none()
    });
    crew.rig.run(6.0);
    let runs_on = crew.rig.host.active().contains(&place_of(LOST));
    expect("the house of the lost player does not run", runs_on);
    let gone = crew.rig.join_again(LOST);
    expect(
        "the lost player had wrong snapshots",
        gone.seen.faults.is_empty(),
    );
    let back_s = (crew.rig).wait_for("the lost player plays again", |rig| {
        rig.is_live(seat, place_of(LOST)) && rig.home(seat) == Some(place_of(LOST))
    });
    expect(
        "the lost player got another seat",
        crew.rig.guests[LOST].client.seat == Some(Seat(seat)),
    );

    // They all come back to the ship.
    let in_s = walk(&mut crew, "the way back", |nth| {
        let mut goals = Vec::new();
        if nth != PILOT {
            goals.push(to([-2.0, 0.0]));
            goals.push(through([2.0, 0.0], FIELD));
            goals.push(to([DOORS_X + 6.0, door_y(nth - 1)]));
        }
        goals.push(to(BESIDE_RAMP));
        goals.push(through(UP_THE_RAMP, ABOARD));
        goals.push(to(AT_DOOR));
        goals.push(to(PLACES_ABOARD[nth]));
        goals
    })?;
    let together = homes(&crew);
    expect(
        "not everybody is in the ship",
        together == [Some(ABOARD); PLAYERS],
    );

    let (vehicle, seat) = (crew.ship, 0);
    let mut sits = Some(Action::EnterSeat { vehicle, seat });
    crew.play("sitting down", 20.0, |crew| {
        let is_down = crew.rig.home(PILOT as u8) == Some(FIELD);
        let mut doing: [Doing; PLAYERS] = std::array::from_fn(|_| Doing {
            is_done: is_down,
            ..Doing::default()
        });
        doing[PILOT].asks = sits.take();
        Ok(doing)
    })?;
    let left_s = travels(&mut crew, "the launch", Destination::Launch, |home| {
        home != FIELD
    })?;
    crew.rig.run(3.0);
    let end = homes(&crew);
    let others = end[1..].iter().all(|home| *home == Some(ABOARD));
    expect("somebody is not in the ship in space", others);
    let mut guests = crew.rig.guests.iter();
    let told_nothing = guests.all(|guest| guest.client.port_news.is_empty());
    expect(
        "the host told the players of crafts at ports, and there are none",
        told_nothing,
    );
    let left: Vec<u32> = crew.rig.host.active().iter().map(|cell| cell.0).collect();

    let detail = format!(
        "the ship was down after {landed_s:.1} s. The six players were at {:?} after {out_s:.1} s, with {running} cells running. The house of the lost player went on running: {runs_on}. That player played on {back_s:.1} s after joining again. Everybody was back after {in_s:.1} s, and the ship was in space {left_s:.1} s after the order. The cells {left:?} are left. {:.0?} kB/s for each player. Not right: {wrong:?}",
        apart.map(|cell| cell.map(|cell| cell.0)),
        crew.sent(),
    );
    let mut probes = Probes::default();
    let pass = wrong.is_empty();
    (crew.rig).end(&mut probes, "six travellers", "", pass, &detail);
    let probe = probes.list.pop().ok_or("the session was not checked")?;
    check(probe.pass, probe.detail)
}

/// The host cannot load the area where the ship wants to land. The host and all six players are
/// told of it once, and the pilot flies back into space.
fn turns_back() -> Result<String, String> {
    let mut crew = gather([])?;
    let site = Destination::Land(id(SITE));
    let mut orders = vec![TravelOrder::Stop, TravelOrder::Go(site)];
    let mut waited = 0_u32;
    let took_s = crew.play("the landing", 60.0, |crew| {
        let home = crew.rig.home(PILOT as u8);
        let ship = home.and_then(|home| craft_in(crew.rig.world(home)?, crew.ship));
        let travel: Option<Travel> = ship.and_then(|ship| ship.travel);
        let is_down = matches!(travel, Some(Travel::Descent(descent)) if !descent.is_up);
        waited += u32::from(is_down);
        // The way down takes 1.5 s. The pilot waits for 6 s more.
        let is_due = match orders.len() {
            2 => true,
            1 => f64::from(waited) * FRAME_S > 7.5,
            _ => false,
        };
        let order = if is_due { orders.pop() } else { None };
        let is_done = orders.is_empty() && order.is_none() && travel.is_none();
        Ok::<[Doing; PLAYERS], String>(std::array::from_fn(|nth| Doing {
            asks: (order.filter(|_| nth == PILOT)).map(Action::OrderTravel),
            is_done,
            ..Doing::default()
        }))
    })?;
    crew.rig.run(3.0);
    let events = || crew.rig.host_events.iter();
    let missing: Vec<&str> = events()
        .filter_map(|event| match event {
            HostEvent::NoModule { module, .. } => Some(module.as_str()),
            _ => None,
        })
        .collect();
    let told: Vec<u8> = events()
        .filter_map(|event| match event {
            HostEvent::Notice { seat, notice, .. } => {
                (*notice == Notice::CannotTravel(Refusal::NoArea)).then_some(seat.0)
            }
            _ => None,
        })
        .collect();
    let mut seats = told.clone();
    seats.sort_unstable();
    let pass = missing == ["field"] && seats == [0, 1, 2, 3, 4, 5];
    let detail = format!(
        "the ship was back in space {took_s:.1} s after the order to land. The host heard of the areas {missing:?} that it could not load, and the players in the seats {told:?} were told why the ship did not land"
    );
    let mut probes = Probes::default();
    (crew.rig).end(&mut probes, "an area that is broken", "", pass, &detail);
    let probe = probes.list.pop().ok_or("the session was not checked")?;
    check(probe.pass, probe.detail)
}

pub fn probes() -> Checks {
    vec![
        (
            "six players land, visit six places, lose one, and fly on together",
            plays(),
        ),
        (
            "six players turn back from an area that the host cannot load",
            turns_back(),
        ),
    ]
}
