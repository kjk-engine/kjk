//! How long the ships of a fleet are on their way, and where they are at each moment.
//!
//! No craft flies while no player is near. A [`Trip`] says beforehand how a flight goes, and
//! the place of the ships follows from the time alone. A trip has three parts. The ships
//! leave a place at their usual speed, they fly fast through the star system or jump to
//! another one, and at the end they come in at their usual speed.

use sim_core::InternId;
use sim_core::quat::{DVec3, cross, dot};

use crate::catalog::UniverseCatalog;
use crate::records::LaneKind;
use crate::traffic::TrafficDef;
use crate::travel::{Arrival, Cruising, Departure, Refusal, Spot, TravelDef};

/// Ships that leave or come in fly at their usual speed for so many metres at least.
const LEAST_WAY_M: f64 = 1_000.0;

/// The ships appear at least so many metres outside of the hull of a station.
const OFF_HULL_M: f64 = 200.0;

/// A body has no hull that ships could come to. They are gone after so many metres, on
/// their way down to it.
const DOWN_M: f64 = 15_000.0;

/// How often the way that a ship flies before it can jump gets twice as long, at most.
const MOST_DOUBLED: u32 = 48;

/// How much farther from the end of a fast flight each point is than the one before.
const FARTHER: f64 = 4.0;

/// How far the ways of different fleets lie beside each other, as a share of the distance.
const FAN: f64 = 0.12;

/// Ships that wait at a place are this share of the way out that ships fly at their usual
/// speed.
const WAITS: f64 = 0.5;

/// The planets move, and so the ways get longer and shorter. All trips that begin in the
/// same hour are the same.
pub const HOUR_MS: u64 = 3_600_000;

/// Where the ships are close to a body or a station: from `inner_m` to `outer_m` metres from
/// its middle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct End {
    inner_m: f64,
    outer_m: f64,
}

/// A point of a fast flight.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Knot {
    /// How long after the start of the flight.
    ms: f64,
    /// How much of the way the ship has behind it, from 0 to 1.
    share: f64,
}

/// How a flight from one place to another goes.
#[derive(Debug, Clone, PartialEq)]
pub struct Trip {
    from: InternId,
    to: InternId,
    ends: [End; 2],
    leave_ms: u64,
    way_ms: u64,
    come_ms: u64,
    /// The fast flight. A jump has none.
    knots: Vec<Knot>,
}

/// Where the ships of a fleet are.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Whereabouts {
    /// Close to a body or a station.
    Near {
        place: InternId,
        /// Metres from the middle of it, along the axes of the star system.
        from_m: DVec3,
        /// Metres per second.
        vel: DVec3,
        /// They leave, or they come in.
        is_leaving: bool,
    },
    /// On a fast flight through a star system.
    Far {
        system: InternId,
        /// Millimetres from the middle of the system.
        at_mm: [i64; 3],
        /// Metres per second.
        vel: DVec3,
    },
    /// In a jump.
    Jumping,
}

fn unit(way: DVec3) -> Option<DVec3> {
    let length = dot(way, way).sqrt();
    (length > 0.0 && length.is_finite()).then(|| way.map(|part| part / length))
}

fn larger(a: f64, b: f64) -> f64 {
    if b > a { b } else { a }
}

/// `way`, turned a little to one side. Each `seed` has another side.
fn fanned(way: DVec3, seed: u64) -> DVec3 {
    let part = |bits: u64| (bits & 0xffff) as f64 / 32_768.0 - 1.0;
    let side = unit(cross(way, [0.0, 0.0, 1.0])).unwrap_or([0.0, 1.0, 0.0]);
    let up = cross(side, way);
    let (left, above) = (part(seed) * FAN, part(seed >> 16) * FAN);
    let turned = std::array::from_fn(|axis| way[axis] + side[axis] * left + up[axis] * above);
    unit(turned).unwrap_or(way)
}

fn between(from: [i64; 3], to: [i64; 3]) -> DVec3 {
    std::array::from_fn(|axis| (to[axis] - from[axis]) as f64)
}

fn moved(from: [i64; 3], way: DVec3, metres: f64) -> [i64; 3] {
    std::array::from_fn(|axis| from[axis] + (way[axis] * metres * 1_000.0).round() as i64)
}

/// The usual speed on a way on which the speed changes evenly from `a` to `b`. The exact one
/// needs a logarithm.
fn typical(a: f64, b: f64) -> f64 {
    (2.0 * (a * b).sqrt() + (a + b) / 2.0) / 3.0
}

/// A flight through one star system.
struct Flight<'a> {
    catalog: &'a UniverseCatalog,
    /// The record of the ships' vehicle.
    ship: InternId,
    rules: &'a TravelDef,
    system: InternId,
    galaxy_ms: u64,
    /// The usual speed of the ships, in metres per second.
    speed: f64,
}

impl Flight<'_> {
    /// The points of the flight between two places.
    fn knots(&self, from: [i64; 3], to: [i64; 3], ends: [f64; 2]) -> Vec<Knot> {
        let way = between(from, to);
        let length = dot(way, way).sqrt() / 1_000.0;
        let at = |at_mm: [i64; 3]| Cruising {
            catalog: self.catalog,
            ship: self.ship,
            galaxy_ms: self.galaxy_ms,
            system: self.system,
            at_mm,
            target: None,
        };
        let charge_ms = f64::from(self.rules.cruise_charge_ms(&at(from)));
        let mut points = vec![0.0];
        // Close to both ends the speed changes fast.
        let reach = |end: f64| {
            let mut far = larger(end, LEAST_WAY_M) * FARTHER;
            std::iter::from_fn(move || {
                let at = far - end;
                far *= FARTHER;
                (at < length / 2.0).then_some(at)
            })
        };
        points.extend(reach(ends[0]));
        points.push(length / 2.0);
        let mut back: Vec<f64> = reach(ends[1]).map(|at| length - at).collect();
        back.reverse();
        points.extend(back);
        points.push(length);
        let mut last = self.speed;
        let mut speed_at = |metres: f64| {
            let share = if length > 0.0 { metres / length } else { 0.0 };
            let ship = at(std::array::from_fn(|axis| {
                from[axis] + (way[axis] * share).round() as i64
            }));
            // The way can lead through a planet, and the ships fly around it.
            last = larger(self.rules.cruise_m_s(&ship).unwrap_or(last), self.speed);
            last
        };
        let mut knots = vec![Knot {
            ms: charge_ms,
            share: 0.0,
        }];
        let mut ms = charge_ms;
        let mut speed = speed_at(0.0);
        for two in points.windows(2) {
            let next = speed_at(two[1]);
            ms += (two[1] - two[0]) / typical(speed, next) * 1_000.0;
            speed = next;
            let share = if length > 0.0 { two[1] / length } else { 1.0 };
            knots.push(Knot { ms, share });
        }
        knots
    }
}

/// The part of space around `at` in which the ships of `def` fly at their usual speed.
pub(crate) fn end_at(
    catalog: &UniverseCatalog,
    def: &TrafficDef,
    at: InternId,
    galaxy_ms: u64,
) -> Option<End> {
    let rules = catalog.travel_in(catalog.place(at)?.system)?;
    let ask = Arrival {
        catalog,
        ship: def.vehicle,
        galaxy_ms,
        at,
        ships_there: 0,
    };
    let surface = catalog.radius_mm(at) as f64 / 1_000.0;
    let outer_m = surface + rules.arrives_m(&ask);
    Some(match catalog.station(at) {
        Some(station) => {
            let inner_m = f64::from(station.reach_m) + OFF_HULL_M;
            End {
                inner_m,
                outer_m: larger(outer_m, inner_m + LEAST_WAY_M),
            }
        }
        None => End {
            inner_m: larger(outer_m - DOWN_M, surface),
            outer_m,
        },
    })
}

/// Where the ships of the fleet `seed` wait close to `place`, in metres from its middle along
/// the axes of the star system. `end` is the space around that place.
pub(crate) fn waiting(
    catalog: &UniverseCatalog,
    (place, end): (InternId, End),
    galaxy_ms: u64,
    seed: u64,
) -> Option<DVec3> {
    let far = end.inner_m + (end.outer_m - end.inner_m) * WAITS;
    let way = fanned(catalog.way_out(place, galaxy_ms)?, seed);
    Some(way.map(|part| part * far))
}

fn whole(ms: f64) -> u64 {
    if ms > 0.0 { ms.round() as u64 } else { 0 }
}

impl Trip {
    /// The flight of the ships of `def` from one body or station to another in the hour
    /// `hour`. There is none when they cannot get there.
    pub fn plan(
        catalog: &UniverseCatalog,
        def: &TrafficDef,
        (from, to): (InternId, InternId),
        hour: u64,
    ) -> Option<Self> {
        let galaxy_ms = hour * HOUR_MS;
        let speed = f64::from(def.speed_m_s);
        let systems = [catalog.place(from)?.system, catalog.place(to)?.system];
        if from == to || speed <= 0.0 {
            return None;
        }
        let end = |at: InternId| end_at(catalog, def, at, galaxy_ms);
        let ends = [end(from)?, end(to)?];
        let slow_ms = |end: End| whole((end.outer_m - end.inner_m) / speed * 1_000.0);
        let flight = Flight {
            catalog,
            ship: def.vehicle,
            rules: catalog.travel_in(systems[0])?,
            system: systems[0],
            galaxy_ms,
            speed,
        };
        let start = catalog.place_mm(from, galaxy_ms)?;
        let mut trip = Self {
            from,
            to,
            ends,
            leave_ms: slow_ms(ends[0]),
            way_ms: 0,
            come_ms: slow_ms(ends[1]),
            knots: Vec::new(),
        };
        if systems[0] == systems[1] {
            let goal = catalog.place_mm(to, galaxy_ms)?;
            let way = unit(between(start, goal))?;
            let outer = ends.map(|end| end.outer_m);
            let (start, goal) = (moved(start, way, outer[0]), moved(goal, way, -outer[1]));
            // The two can be so close that nobody needs a fast flight.
            if dot(between(start, goal), way) > 0.0 {
                trip.knots = flight.knots(start, goal, outer);
                trip.way_ms = whole(trip.knots.last()?.ms);
            }
            return Some(trip);
        }
        let ask = |at_mm: [i64; 3]| Departure {
            catalog,
            ship: def.vehicle,
            galaxy_ms,
            from: Spot::In {
                system: systems[0],
                at_mm,
            },
            to,
            drive: 1.0,
        };
        let here = ask(start);
        let lane = here.lane();
        let gate = lane
            .filter(|lane| lane.record.kind == LaneKind::Gate)
            .map(|lane| {
                let end = match lane.systems[0] == systems[0] {
                    true => &lane.record.from,
                    false => &lane.record.to,
                };
                InternId::of(end)
            });
        let drive = match gate {
            Some(_) => def.drive.unwrap_or(1.0),
            None => def.drive?,
        };
        let jump = |at_mm: [i64; 3]| {
            let ask = Departure {
                drive,
                ..ask(at_mm)
            };
            flight.rules.plans(&ask)
        };
        let time = |plan: crate::JumpPlan| u64::from(plan.charge_ms) + u64::from(plan.jump_ms);
        if let Some(gate) = gate.and_then(|gate| catalog.place_mm(gate, galaxy_ms)) {
            let away = between(start, gate);
            let far_m = dot(away, away).sqrt() / 1_000.0;
            let plan = jump(gate).ok()?;
            let to_gate = match unit(away).filter(|_| far_m > ends[0].outer_m) {
                Some(way) => {
                    let from = moved(start, way, ends[0].outer_m);
                    flight.knots(from, gate, [ends[0].outer_m, 0.0]).last()?.ms
                }
                None => 0.0,
            };
            trip.way_ms = whole(to_gate) + time(plan);
            return Some(trip);
        }
        let way = catalog.way_out(from, galaxy_ms)?;
        let mut far_m = ends[0].outer_m;
        for _ in 0..MOST_DOUBLED {
            let at = moved(start, way, far_m);
            match jump(at) {
                Ok(plan) => {
                    let out_ms = match far_m > ends[0].outer_m {
                        true => {
                            let from = moved(start, way, ends[0].outer_m);
                            let out = [ends[0].outer_m, far_m];
                            flight.knots(from, at, out).last()?.ms
                        }
                        false => 0.0,
                    };
                    trip.way_ms = whole(out_ms) + time(plan);
                    return Some(trip);
                }
                Err(Refusal::TooClose(_)) => far_m *= 2.0,
                Err(_) => return None,
            }
        }
        None
    }

    /// How long the ships are on their way, in milliseconds.
    pub fn whole_ms(&self) -> u64 {
        self.leave_ms + self.way_ms + self.come_ms
    }

    pub fn is_jump(&self) -> bool {
        self.knots.is_empty() && self.way_ms > 0
    }

    /// The way from one end of the trip that the ships of the fleet `seed` take there, with
    /// the length 1. It points away from the place.
    fn way_from(
        &self,
        catalog: &UniverseCatalog,
        nth: usize,
        galaxy_ms: u64,
        seed: u64,
    ) -> Option<DVec3> {
        let [own, other] = match nth {
            0 => [self.from, self.to],
            _ => [self.to, self.from],
        };
        let way = match self.is_jump() {
            true => catalog.way_out(own, galaxy_ms)?,
            false => unit(between(
                catalog.place_mm(own, galaxy_ms)?,
                catalog.place_mm(other, galaxy_ms)?,
            ))?,
        };
        Some(fanned(way, seed))
    }

    /// Where the ships are `gone_ms` after they left.
    pub fn at(
        &self,
        catalog: &UniverseCatalog,
        gone_ms: u64,
        galaxy_ms: u64,
        seed: u64,
    ) -> Option<Whereabouts> {
        let near = |nth: usize, share: f64| {
            let end = self.ends[nth];
            let way = self.way_from(catalog, nth, galaxy_ms, seed)?;
            let far = end.inner_m + (end.outer_m - end.inner_m) * share;
            let ms = [self.leave_ms, self.come_ms][nth];
            let speed = (end.outer_m - end.inner_m) / larger(ms as f64, 1.0) * 1_000.0;
            let is_leaving = nth == 0;
            let speed = if is_leaving { speed } else { -speed };
            Some(Whereabouts::Near {
                place: if is_leaving { self.from } else { self.to },
                from_m: way.map(|part| part * far),
                vel: way.map(|part| part * speed),
                is_leaving,
            })
        };
        if gone_ms < self.leave_ms {
            return near(0, gone_ms as f64 / self.leave_ms as f64);
        }
        let gone_ms = gone_ms - self.leave_ms;
        if gone_ms >= self.way_ms {
            let left_ms = self.come_ms.saturating_sub(gone_ms - self.way_ms);
            return near(1, left_ms as f64 / larger(self.come_ms as f64, 1.0));
        }
        if self.is_jump() {
            return Some(Whereabouts::Jumping);
        }
        let ms = gone_ms as f64;
        let next = self.knots.partition_point(|knot| knot.ms <= ms);
        let (share, per_ms) = match (next.checked_sub(1), self.knots.get(next)) {
            (Some(last), Some(next)) => {
                let last = self.knots[last];
                let per_ms = (next.share - last.share) / (next.ms - last.ms);
                (last.share + (ms - last.ms) * per_ms, per_ms)
            }
            // The engines still charge.
            (None, _) => (0.0, 0.0),
            (Some(_), None) => (1.0, 0.0),
        };
        let place = |nth: usize, id: InternId| {
            let way = self.way_from(catalog, nth, galaxy_ms, seed)?;
            Some(moved(
                catalog.place_mm(id, galaxy_ms)?,
                way,
                self.ends[nth].outer_m,
            ))
        };
        let (from, to) = (place(0, self.from)?, place(1, self.to)?);
        let way = between(from, to);
        Some(Whereabouts::Far {
            system: catalog.place(self.from)?.system,
            at_mm: std::array::from_fn(|axis| from[axis] + (way[axis] * share).round() as i64),
            vel: way.map(|part| part * per_ms),
        })
    }

    /// Where the ships of the fleet `seed` begin the part of their way at one end of the trip
    /// that they fly at their usual speed, or where they end it, close to the place and far
    /// from it. Both are in metres from the middle of the place, along the axes of the star
    /// system.
    pub fn ways(
        &self,
        catalog: &UniverseCatalog,
        is_leaving: bool,
        galaxy_ms: u64,
        seed: u64,
    ) -> Option<[DVec3; 2]> {
        let way = self.way_from(catalog, usize::from(!is_leaving), galaxy_ms, seed)?;
        let far = self.reach_m(is_leaving);
        Some(far.map(|far| way.map(|part| part * far)))
    }

    /// The body or the station at which the trip begins, and the one at which it ends.
    pub fn places(&self) -> [InternId; 2] {
        [self.from, self.to]
    }

    /// How long after the start of the trip the ships are `far_m` metres away from one of its
    /// ends, at their usual speed.
    pub fn gone_ms(&self, is_leaving: bool, far_m: f64) -> u64 {
        let end = self.ends[usize::from(!is_leaving)];
        let share = (far_m - end.inner_m) / (end.outer_m - end.inner_m);
        let share = if share > 0.0 { share } else { 0.0 };
        let share = if share < 1.0 { share } else { 1.0 };
        match is_leaving {
            true => whole(self.leave_ms as f64 * share),
            false => self.leave_ms + self.way_ms + whole(self.come_ms as f64 * (1.0 - share)),
        }
    }

    /// How far from the middle of the place the ships begin their way and end it, in metres,
    /// and how far away they begin or end their fast flight.
    pub fn reach_m(&self, is_leaving: bool) -> [f64; 2] {
        let end = self.ends[usize::from(!is_leaving)];
        [end.inner_m, end.outer_m]
    }
}
