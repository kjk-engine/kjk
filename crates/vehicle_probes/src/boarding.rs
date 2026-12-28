//! The proof of docking as a group. Six players are in one session over a bad
//! connection. Four of them are in one ship. It docks at a station that turns, all
//! four walk into the station and back, and they fly away together. The other two
//! fly around the station the whole time, so their ships pass its windows.
//!
//! The players know only what their computers were sent. What the four see of the
//! ships outside is measured on their own computers. [`Rig`] compares every snapshot
//! that these rebuild with the host's own world, and it repeats the whole recording.

use std::collections::BTreeMap;
use std::sync::Arc;

use collision::{BoxWorld, UNIT};
use net::probes::Probes;
use sim::action::Action;
use sim::probe::{Checks, check};
use sim::{Command, Seat, TickInput};
use sim_core::quat::DVec3;
use sim_core::{CellId, SimId};
use sim_world::craft::CraftBody;

use crate::crew::{
    Crew, Docking, Doing, FRAME_S, Goal, Leaving, PILOT, StandUp, WALKER, Walk, craft_in, later,
    through, to, turn_to,
};
use crate::docks::{ABOARD, FLOOR_M, INSIDE, Voyage, level_at, level_of};
use crate::squadron::board;
use crate::{CELL as SPACE, Drive, ahead, empty_module, soles, turning, vehicles};

/// The players in the ship. Their seats in the session are 0 to 3.
const GROUP: usize = 4;
/// All players. The last two have ships of their own.
const PLAYERS: usize = 6;

/// How far the ports are apart when the players join, in metres.
const START_GAP_M: f64 = 9.0;

/// Where each player of the group stands in the ship.
const PLACES_ABOARD: [[f32; 2]; GROUP] = [[5.0, 0.6], [5.0, -0.8], [-2.0, 0.8], [-5.0, -0.8]];
/// Where each player of the group stands in the station.
const PLACES_INSIDE: [[f32; 2]; GROUP] = [[31.0, 1.0], [31.0, -1.0], [27.0, 1.0], [27.0, -1.0]];

/// The players go through a doorway one after the other, so many seconds apart.
const TURN_S: f64 = 2.5;
/// In this order they go.
const ORDER: [usize; GROUP] = [2, 3, WALKER, PILOT];

/// How long the group looks out of the station, in seconds.
const LOOKS_S: f64 = 30.0;

/// How far the other two ships fly around the middle of the station, in metres.
const CIRCLE_M: [f64; 2] = [160.0, 220.0];

/// A ship as a player's computer had it.
#[derive(Clone, Copy)]
struct Seen {
    tick: u64,
    at: DVec3,
    vel: DVec3,
}

/// What the group saw of the ships outside, and how well they stood.
#[derive(Default)]
struct Watched {
    last: BTreeMap<(usize, SimId), Seen>,
    /// The most that a ship was beside the place where its velocity had taken it
    /// since the snapshot before, in metres.
    jump_m: f64,
    /// The oldest picture of open space that somebody inside had, in ticks.
    oldest: u64,
    /// For how many frames somebody inside did not have a ship outside at all.
    missing: u32,
    /// How near to the middle of the station a ship passed while somebody stood in
    /// the station, in metres.
    nearest_m: f64,
    /// How far around the station the ships flew in that time, in degrees.
    around_deg: f64,
    bearings: BTreeMap<SimId, f64>,
    /// The most that somebody's feet were above or below the floor, in metres.
    off_floor_m: f32,
}

struct Group {
    crew: Crew,
    /// The ships of the other two players.
    others: [SimId; 2],
    watched: Watched,
}

impl Group {
    /// The group is in the ship in front of the station. Two of them sit and two
    /// stand. The other two have flown some way.
    fn gather() -> Result<Self, String> {
        let catalog = Arc::new(vehicles()?);
        let space = level_of("void", BoxWorld::new(), &catalog).with_module(empty_module()?);
        let mut drive = Drive::with_seats(space.clone(), true, PLAYERS as u8)?;
        // They fly away from the place where the station will be.
        let mut others = [SimId(0); 2];
        for (nth, ship) in others.iter_mut().enumerate() {
            let seat = Seat((GROUP + nth) as u8);
            *ship = board(&mut drive, seat, 60.0 * nth as f32)?;
        }
        let mut voyage = Voyage::from_drive(drive, START_GAP_M, 4.0)?;
        let vehicle = voyage.drive.craft;
        let mut input = TickInput::default();
        input.act(Seat(WALKER as u8), Action::EnterSeat { vehicle, seat: 1 });
        voyage.drive.tick(&input);
        let mut voyage = voyage.with_insides()?;
        for (nth, place) in PLACES_ABOARD.iter().enumerate().skip(2) {
            stand_in(&mut voyage.drive, Seat(nth as u8), *place)?;
        }
        let levels = [SPACE, ABOARD, INSIDE]
            .map(|cell| (cell, level_at(cell, &space, &catalog)))
            .into();
        let mut crew = Crew::begin(voyage, catalog, levels, PLAYERS as u8);
        // Who joins gets the own cell first and open space a moment later.
        crew.rig.wait_for("everybody has open space", |rig| {
            (0..PLAYERS as u8).all(|seat| rig.is_live(seat, SPACE))
        });
        Ok(Self {
            crew,
            others,
            watched: Watched::default(),
        })
    }

    /// The group plays until it is done, and the other two fly around the station.
    fn play(
        &mut self,
        what: &str,
        most_s: f64,
        mut each: impl FnMut(&Crew) -> Result<[Doing; GROUP], String>,
    ) -> Result<f64, String> {
        let (others, watched) = (self.others, &mut self.watched);
        self.crew.play(what, most_s, |crew| {
            watched.look(crew, &others);
            let [a, b, c, d] = each(crew)?;
            let [e, f] = [0, 1].map(|nth| Doing {
                command: flies_around(crew, nth, others[nth]).unwrap_or_else(Command::default),
                is_done: true,
                ..Doing::default()
            });
            Ok([a, b, c, d, e, f])
        })
    }

    /// The group walks through the door, one after the other. Who is there stands
    /// still.
    fn walk(&mut self, what: &str, goals: impl Fn(usize) -> Vec<Goal>) -> Result<f64, String> {
        let mut walks: Vec<Walk> = (0..GROUP).map(|nth| Walk::of(nth, &goals(nth))).collect();
        let mut frame = 0_u32;
        self.play(what, 60.0, |crew| {
            frame += 1;
            let now = f64::from(frame) * FRAME_S;
            Ok(std::array::from_fn(|nth| {
                let turn = ORDER.iter().position(|one| *one == nth).unwrap_or(0);
                match now < turn as f64 * TURN_S {
                    true => Doing::default(),
                    false => walks[nth].next(crew),
                }
            }))
        })
    }

    /// The cells in which the group is by the host's world.
    fn homes(&self) -> [Option<CellId>; GROUP] {
        std::array::from_fn(|nth| self.crew.rig.home(nth as u8))
    }
}

/// Puts the character of `seat` on the deck of the ship.
pub(crate) fn stand_in(drive: &mut Drive, seat: Seat, place: [f32; 2]) -> Result<(), String> {
    stand_at(drive, seat, (ABOARD, [place[0], place[1], FLOOR_M]))
}

/// Puts a player into the cell `to`, with the soles at `place`, in metres.
pub(crate) fn stand_at(
    drive: &mut Drive,
    seat: Seat,
    (to, place): (CellId, [f32; 3]),
) -> Result<(), String> {
    let universe = &mut drive.universe;
    let from = universe.seat_cell(seat).ok_or("a player is in no cell")?;
    let body = (universe.cell_mut(from)).and_then(|cell| Some(cell.snapshot().body(seat)?.id));
    let body = body.ok_or("a player is gone")?;
    if from != to && !universe.rehome_entity(body, from, to) {
        return Err(format!("{seat:?} does not get into {to:?}"));
    }
    let mut origin = place.map(|metres| metres / UNIT);
    origin[2] -= sim::motion::SOLE_Z;
    let cell = universe.cell_mut(to).ok_or("the cell does not run")?;
    let is_there = cell.sim_mut().put_character(body, origin);
    (is_there.then_some(())).ok_or(format!("{seat:?} is not in {to:?}"))
}

/// Flies the ship of the player `GROUP + nth` around the station. The goal is always
/// a little further along the circle than the ship.
fn flies_around(crew: &Crew, nth: usize, ship: SimId) -> Option<Command> {
    let player = GROUP + nth;
    let space = crew.sees(player, SPACE)?;
    let late = crew.late(player, SPACE);
    let own = later(&craft_in(space, ship)?.body?.body, late);
    let hub = craft_in(space, crew.station)?.body?.body.pos.metres();
    let at = own.pos.metres();
    // One flies to the left and the other one to the right.
    let way = if nth == 0 { 35.0_f64 } else { -35.0 };
    let bearing = (at[1] - hub[1]).atan2(at[0] - hub[0]) + way.to_radians();
    let goal = [
        hub[0] + CIRCLE_M[nth] * bearing.cos(),
        hub[1] + CIRCLE_M[nth] * bearing.sin(),
        hub[2] + 10.0,
    ];
    let to_goal = std::array::from_fn(|axis| goal[axis] - at[axis]);
    let turn = turn_to(own.rot, to_goal, [0.0, 0.0, 1.0]);
    Some(turning(ahead(0.4), turn))
}

fn seen(body: &CraftBody, tick: u64) -> Seen {
    Seen {
        tick,
        at: body.body.pos.metres(),
        vel: body.body.vel.map(f64::from),
    }
}

impl Watched {
    /// Looks at what the group's computers have now.
    fn look(&mut self, crew: &Crew, others: &[SimId; 2]) {
        let now = crew.rig.host.tick();
        for player in 0..GROUP {
            let seat = Seat(player as u8);
            let home = crew.rig.home(seat.0);
            let Some(cell) = home.filter(|cell| [ABOARD, INSIDE].contains(cell)) else {
                continue;
            };
            let own = crew
                .rig
                .world(cell)
                .and_then(|world| world.body(seat)?.player);
            if let Some(own) = own.filter(|own| own.ground.is_some()) {
                self.off_floor_m = self.off_floor_m.max((soles(&own)[2] - FLOOR_M).abs());
            }
            let Some(space) = crew.sees(player, SPACE) else {
                self.missing += 1;
                continue;
            };
            self.oldest = self.oldest.max(now.saturating_sub(space.tick));
            for ship in others {
                let Some(body) = craft_in(space, *ship).and_then(|craft| craft.body) else {
                    self.missing += 1;
                    continue;
                };
                self.step(player, *ship, seen(&body, space.tick));
            }
        }
        let is_inside = (0..GROUP).any(|nth| crew.rig.home(nth as u8) == Some(INSIDE));
        if let Some(world) = crew.rig.world(SPACE).filter(|_| is_inside) {
            let at = |id| Some(craft_in(world, id)?.body?.body.pos.metres());
            for ship in others {
                let Some((ship_at, hub)) = at(*ship).zip(at(crew.station)) else {
                    continue;
                };
                let way: [f64; 2] = std::array::from_fn(|axis| ship_at[axis] - hub[axis]);
                let near = way[0].hypot(way[1]);
                if self.nearest_m == 0.0 || near < self.nearest_m {
                    self.nearest_m = near;
                }
                let bearing = way[1].atan2(way[0]).to_degrees();
                if let Some(old) = self.bearings.insert(*ship, bearing) {
                    let moved = (bearing - old + 540.0).rem_euclid(360.0) - 180.0;
                    self.around_deg += moved.abs();
                }
            }
        }
    }

    /// A ship on a player's screen moves on to a newer snapshot.
    fn step(&mut self, player: usize, ship: SimId, new: Seen) {
        let old = self.last.get(&(player, ship)).copied();
        if old.is_some_and(|old| old.tick >= new.tick) {
            return;
        }
        self.last.insert((player, ship), new);
        let Some(old) = old else { return };
        let seconds = (new.tick - old.tick) as f64 * FRAME_S;
        // The velocity in between is unknown after many lost packets.
        if seconds < 0.2 {
            let beside: DVec3 = std::array::from_fn(|axis| {
                let flown = 0.5 * (old.vel[axis] + new.vel[axis]) * seconds;
                new.at[axis] - old.at[axis] - flown
            });
            let jump = sim_core::quat::dot(beside, beside).sqrt();
            self.jump_m = self.jump_m.max(jump);
        }
    }
}

fn plays() -> Result<String, String> {
    let mut group = Group::gather()?;
    let mut said = Vec::new();

    let mut docking = Docking::default();
    let took = group.play("docking", 60.0, |crew| {
        Ok([
            docking.next(crew)?,
            Doing::done(),
            Doing::done(),
            Doing::done(),
        ])
    })?;
    said.push(format!("the ship docked after {took:.0} s"));

    // Everybody gets up and goes over.
    let mut stand_up = [StandUp::of(PILOT), StandUp::of(WALKER)];
    group.play("standing up", 10.0, |crew| {
        let [a, b] = &mut stand_up;
        Ok([a.next(crew), b.next(crew), Doing::done(), Doing::done()])
    })?;
    let into = |nth: usize| {
        vec![
            to([3.0, 0.4]),
            through([3.0, 4.2], INSIDE),
            to([34.5, 0.0]),
            to(PLACES_INSIDE[nth]),
        ]
    };
    let took = group.walk("the way into the station", into)?;
    if group.homes() != [Some(INSIDE); GROUP] {
        return Err(format!("the group is in {:?}", group.homes()));
    }
    said.push(format!(
        "four players were in the station {took:.0} s later"
    ));
    let mut frames = 0_u32;
    group.play("looking out", LOOKS_S + 1.0, |_| {
        frames += 1;
        let is_done = f64::from(frames) * FRAME_S > LOOKS_S;
        Ok(std::array::from_fn(|_| Doing {
            is_done,
            ..Doing::default()
        }))
    })?;
    let back = |nth: usize| {
        vec![
            to([35.5, 0.0]),
            through([39.3, 0.0], ABOARD),
            to([3.0, 0.4]),
            to(PLACES_ABOARD[nth]),
        ]
    };
    let took = group.walk("the way back", back)?;
    if group.homes() != [Some(ABOARD); GROUP] {
        return Err(format!("the group is in {:?}", group.homes()));
    }
    said.push(format!("they were back in the ship after {took:.0} s"));

    // Two sit down, and the ship flies away with all four.
    let vehicle = group.crew.ship;
    let mut frames = 0_u32;
    group.play("sitting down", 20.0, |crew| {
        frames += 1;
        let sits = |player: usize| {
            if crew.own(player).is_some_and(|own| own.cell == SPACE) {
                return Doing::done();
            }
            let seat = player as u8;
            Doing {
                asks: (frames % 250 == 1).then_some(Action::EnterSeat { vehicle, seat }),
                ..Doing::default()
            }
        };
        Ok([sits(PILOT), sits(WALKER), Doing::done(), Doing::done()])
    })?;
    let mut leaving = Leaving::default();
    group.play("leaving the port", 30.0, |crew| {
        Ok([
            leaving.next(crew)?,
            Doing::done(),
            Doing::done(),
            Doing::done(),
        ])
    })?;
    let stayed = group.homes()[2..] == [Some(ABOARD); 2];

    let (crew, watched) = (group.crew, group.watched);
    said.push(format!(
        "the other two ships flew {:.1} times around the station while somebody was in it and came as close as {:.0} m to its middle",
        watched.around_deg / 360.0,
        watched.nearest_m
    ));
    said.push(format!(
        "from inside no ship was more than {:.1} mm beside its way, the picture of space was at most {} ms old, and a ship was missing for {} frames",
        watched.jump_m * 1_000.0,
        watched.oldest * 8,
        watched.missing
    ));
    said.push(format!(
        "nobody was more than {:.1} mm off a floor",
        watched.off_floor_m * 1_000.0
    ));
    let sent = crew.sent();
    said.push(format!("{sent:.0?} KB/s to the players"));
    said.push(crew.rig.times());
    let crossings = crew.rig.crossings;
    said.push(format!("{crossings} changes of cell"));
    // Two get up and sit down again, and four go there and back.
    let fine = crossings == 12
        && stayed
        && watched.jump_m < 0.05
        && watched.missing == 0
        && watched.around_deg > 720.0
        && watched.off_floor_m < 0.02;
    let mut probes = Probes::default();
    (crew.rig).end(&mut probes, "a group", "", fine, &said.join(". "));
    let probe = probes.list.pop().ok_or("the session was not checked")?;
    check(probe.pass, probe.detail)
}

/// The probe group `docking as a group`.
pub fn probes() -> Checks {
    vec![(
        "four players dock and walk into a station while two ships fly around it",
        plays(),
    )]
}
