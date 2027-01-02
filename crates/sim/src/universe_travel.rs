//! How ships travel between the places of a galaxy.
//!
//! A cell of open space is measured in the coordinates of the universe, which reach a few
//! billion kilometres. A galaxy is far larger, and its planets move. So the coordinates are
//! divided into large cubes, the zones, and each zone says which place of the galaxy its
//! middle is ([`Origin`]). Two cells are close to each other in the universe exactly when
//! they are close to each other in the galaxy, and the rest of the universe needs to know
//! nothing of planets ([`crate::universe_space`]).
//!
//! A ship on its way ([`Travel`]) has a cell for itself, its crew and its squad, and it rests
//! in there. That cell is nowhere in the universe until the ship arrives. Then it is
//! measured from the zone of the place where the ship is. The travel rules of the galaxy
//! ([`space_api::TravelRules`]) say how fast a ship is and whether it gets through.
//!
//! Everything happens at the end of a tick and follows from the crafts and from [`Journeys`]
//! alone. So a replay does the same without being told.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use sim_core::craft::Journey;
use sim_core::quat::{DVec3, cross, dot};
use sim_core::universe::{CellFrame, CellKind, CrossingEntry};
use sim_core::{CellId, CraftPos, DetQuat, InternId, MAX_ORIGIN_MM, SimId, SimRng};
use sim_world::travel::{Cruise, Descent, Goal, Jump, Refusal, Travel};
use space_api::records::BodyKind;
use space_api::{Arrival, Cruising, Departure, JumpPlan, Spot, Stage, TravelDef, UniverseCatalog};

use crate::action::TravelOrder;
use crate::hooks::Hooks;
use crate::input::Seat;
use crate::notice::{Notice, Notices};
use crate::universe::Universe;
use crate::universe_space::{LOOKS_MS, Place, place, within};
use crate::wire::{DecodeError, Reader, Writer};
use crate::world::craft_facts::{CellPlace, InGalaxy, OwnShip, ShipSeen};
use crate::world::craft_travel::{self, Ship};
use crate::world::ship_fight;

/// How wide a zone is, in millimetres. That is 40 million kilometres.
const ZONE_MM: i64 = 40_000_000_000_000;

/// So many zones are beside each other along X, and as many along Y.
const ROW: u32 = 64;

/// How far from the middle of a zone something can be at most, in millimetres.
const REACH_MM: i64 = ZONE_MM / 4;

/// A ship far from every planet comes out in the zone of an earlier one when it is at most
/// this far away from its middle, in millimetres. That is 100,000 kilometres.
const SHARED_MM: i64 = 100_000_000_000;

const MM_PER_KM: i64 = 1_000_000;

/// Ships that arrive at the same place come out this far beside each other, in millimetres.
const BESIDE_MM: f64 = 2_000_000.0;

/// How much farther away from everything that way is, in millimetres. That is 50 kilometres.
const CLEARS_MM: f64 = 50_000_000.0;

/// Ships that arrive at the same place come out in rows of so many.
const IN_A_ROW: usize = 64;

/// A place in the galaxy that is the middle of a zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// The middle of a body, or a station. The zone moves along with it.
    At(InternId),
    /// A place in a star system that does not move.
    In { system: InternId, at_mm: [i64; 3] },
    /// A place between the stars, in kilometres of the galaxy.
    Between([i64; 3]),
}

impl Origin {
    /// The place that is `rel` millimetres away from this one.
    fn spot(self, rel: Place, sky: &Sky) -> Option<Spot> {
        let add = |at: [i64; 3]| std::array::from_fn(|axis| at[axis] + rel[axis]);
        Some(match self {
            Self::At(id) => Spot::In {
                system: sky.catalog.place(id)?.system,
                at_mm: add(sky.catalog.place_mm(id, sky.galaxy_ms)?),
            },
            Self::In { system, at_mm } => Spot::In {
                system,
                at_mm: add(at_mm),
            },
            Self::Between(at) => {
                Spot::Between(std::array::from_fn(|axis| at[axis] + rel[axis] / MM_PER_KM))
            }
        })
    }

    /// How far `other` is from this place, in millimetres, when both are places of the same
    /// kind that do not move and are close to each other.
    fn close_to(self, other: Self) -> Option<Place> {
        let (from, to, unit) = match (self, other) {
            (
                Self::In { system, at_mm },
                Self::In {
                    system: own,
                    at_mm: to,
                },
            ) if system == own => (at_mm, to, 1),
            (Self::Between(from), Self::Between(to)) => (from, to, MM_PER_KM),
            _ => return None,
        };
        let away: [i128; 3] = std::array::from_fn(|axis| {
            (i128::from(to[axis]) - i128::from(from[axis])) * i128::from(unit)
        });
        (away.iter().all(|part| part.abs() <= i128::from(SHARED_MM)))
            .then(|| away.map(|part| part as i64))
    }

    fn encode(self, out: &mut Writer) {
        let (kind, id, at) = match self {
            Self::At(id) => (0, id, [0; 3]),
            Self::In { system, at_mm } => (1, system, at_mm),
            Self::Between(at) => (2, InternId::NONE, at),
        };
        out.u8(kind);
        id.encode(out);
        for part in at {
            out.u64(part as u64);
        }
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let at = input.at();
        let (kind, id) = (input.u8()?, InternId::decode(input)?);
        let place = [
            input.u64()? as i64,
            input.u64()? as i64,
            input.u64()? as i64,
        ];
        Ok(match kind {
            0 => Self::At(id),
            1 => Self::In {
                system: id,
                at_mm: place,
            },
            2 => Self::Between(place),
            _ => return Err(input.invalid("place of the galaxy", at)),
        })
    }
}

/// Something that happened to a ship that travels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TravelEvent {
    pub ship: SimId,
    pub what: TravelStep,
}

/// What happened to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TravelStep {
    /// The engines or the drive began to charge.
    Charging(Goal),
    /// They stopped before they were charged.
    Stopped(Goal),
    /// The ship began a fast flight through its star system.
    Started(Option<InternId>),
    /// It ended that flight, close to this body or station or far from all.
    Ended(Option<InternId>),
    /// The ship jumped towards this body or station.
    Entered(InternId),
    /// Something pulled it out of its jump, on this lane or on none.
    Interdicted(Option<InternId>),
    /// It came out of its jump into space, close to this body or station.
    Exited(InternId),
    /// The ship left space, on its way down to this area.
    Descending(InternId),
    /// It stands in the area.
    Landed(InternId),
    /// It took off from this area.
    Launched(InternId),
    /// It came out into space after that, close to this body or station.
    Risen(InternId),
}

/// Whether a ship could come out at a place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Appears {
    Yes,
    /// Too much is going on there.
    Later,
    /// The place is not in the records any longer.
    Nowhere,
}

/// The cell that a ship gets as soon as it leaves, or that of the area where it lands. It
/// is known early, so that the clients of the players on board can load it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Berth {
    cell: CellId,
    seats: BTreeSet<Seat>,
    since_ms: u64,
}

/// The fight that waited for a ship on a lane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Ambush {
    /// The record of the kind `encounter`.
    fight: InternId,
    since_ms: u64,
}

/// What the universe remembers of ships that travel.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Journeys {
    /// How far the time of the galaxy is ahead of the clock of the game, in milliseconds.
    ahead_ms: i64,
    /// What the middle of each zone is.
    zones: BTreeMap<u32, Origin>,
    /// The cells of the ships that are on their way.
    on_way: BTreeMap<CellId, SimId>,
    berths: BTreeMap<SimId, Berth>,
    ambushes: BTreeMap<SimId, Ambush>,
    /// The ships whose journey ends in the next tick ([`Universe::interrupt_travel`]).
    interrupts: BTreeSet<SimId>,
}

impl Journeys {
    pub(crate) fn is_on_way(&self, cell: CellId) -> bool {
        self.on_way.contains_key(&cell)
    }

    /// The ship that is on its way in the cell `cell`.
    pub(crate) fn lead(&self, cell: CellId) -> Option<SimId> {
        self.on_way.get(&cell).copied()
    }

    /// The ships in `gone` are no longer in this universe.
    pub(crate) fn forget(&mut self, gone: &[SimId]) {
        self.on_way.retain(|_, ship| !gone.contains(ship));
        for ship in gone {
            self.berths.remove(ship);
            self.ambushes.remove(ship);
            self.interrupts.remove(ship);
        }
    }

    /// The cells that ships will leave into soon, each with the players on board.
    pub(crate) fn berths(&self) -> impl Iterator<Item = (CellId, &BTreeSet<Seat>)> {
        (self.berths.values()).map(|berth| (berth.cell, &berth.seats))
    }

    /// The zone for `rel` millimetres beside `origin`, and how far that is from the middle
    /// of the zone. A place without a zone gets one.
    fn zone(&mut self, origin: Origin, rel: Place) -> (u32, Place) {
        let known = (self.zones.iter()).find_map(|(nth, middle)| {
            let away = match *middle == origin {
                true => [0; 3],
                false => middle.close_to(origin)?,
            };
            Some((*nth, std::array::from_fn(|axis| away[axis] + rel[axis])))
        });
        known.unwrap_or_else(|| {
            let free = (1..).find(|nth| !self.zones.contains_key(nth));
            let nth = free.unwrap_or(u32::MAX);
            self.zones.insert(nth, origin);
            (nth, rel)
        })
    }

    pub(crate) fn encode(&self, out: &mut Writer) {
        out.u64(self.ahead_ms as u64);
        out.u32(self.zones.len() as u32);
        for (nth, origin) in &self.zones {
            out.u32(*nth);
            origin.encode(out);
        }
        out.u32(self.on_way.len() as u32);
        for (cell, ship) in &self.on_way {
            out.u32(cell.0);
            out.u32(ship.0);
        }
        out.u32(self.berths.len() as u32);
        for (ship, berth) in &self.berths {
            out.u32(ship.0);
            out.u32(berth.cell.0);
            out.u64(berth.since_ms);
            out.u32(berth.seats.len() as u32);
            for seat in &berth.seats {
                out.u8(seat.0);
            }
        }
        out.u32(self.ambushes.len() as u32);
        for (ship, ambush) in &self.ambushes {
            out.u32(ship.0);
            ambush.fight.encode(out);
            out.u64(ambush.since_ms);
        }
        out.u32(self.interrupts.len() as u32);
        for ship in &self.interrupts {
            out.u32(ship.0);
        }
    }

    pub(crate) fn decode(input: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let mut own = Self {
            ahead_ms: input.u64()? as i64,
            ..Self::default()
        };
        for _ in 0..input.u32()? {
            own.zones.insert(input.u32()?, Origin::decode(input)?);
        }
        for _ in 0..input.u32()? {
            (own.on_way).insert(CellId(input.u32()?), SimId(input.u32()?));
        }
        for _ in 0..input.u32()? {
            let (ship, cell) = (SimId(input.u32()?), CellId(input.u32()?));
            let since_ms = input.u64()?;
            let seats = (0..input.u32()?).map(|_| Ok(Seat(input.u8()?)));
            let seats = seats.collect::<Result<_, DecodeError>>()?;
            let berth = Berth {
                cell,
                seats,
                since_ms,
            };
            own.berths.insert(ship, berth);
        }
        for _ in 0..input.u32()? {
            let ship = SimId(input.u32()?);
            let ambush = Ambush {
                fight: InternId::decode(input)?,
                since_ms: input.u64()?,
            };
            own.ambushes.insert(ship, ambush);
        }
        for _ in 0..input.u32()? {
            own.interrupts.insert(SimId(input.u32()?));
        }
        Ok(own)
    }
}

/// The middle of a zone in the coordinates of the universe.
fn middle_of(zone: u32) -> Place {
    let along = [zone % ROW, zone / ROW % ROW, zone / (ROW * ROW)];
    along.map(|nth| i64::from(nth) * ZONE_MM)
}

/// The zone that has the place `at`, and how far `at` is from its middle.
fn zone_of(at: Place) -> Option<(u32, Place)> {
    let along = at.map(|at| (at + ZONE_MM / 2).div_euclid(ZONE_MM));
    let [x, y, z] = [
        u32::try_from(along[0]).ok().filter(|nth| *nth < ROW)?,
        u32::try_from(along[1]).ok().filter(|nth| *nth < ROW)?,
        u32::try_from(along[2]).ok()?,
    ];
    let rel = std::array::from_fn(|axis| at[axis] - along[axis] * ZONE_MM);
    Some((x + y * ROW + z * ROW * ROW, rel))
}

/// The star systems at one moment.
pub(crate) struct Sky {
    pub catalog: Arc<UniverseCatalog>,
    galaxy_ms: u64,
    /// The rule `space.travel.most_ships`.
    most_ships: u32,
}

impl Sky {
    /// The rules for a ship that is at `from`. Between the stars they are those of the system
    /// that it wants to go to.
    fn rules(&self, from: Spot, to: Option<InternId>) -> Option<&TravelDef> {
        let system = match from {
            Spot::In { system, .. } => system,
            Spot::Between(_) => self.catalog.place(to?)?.system,
        };
        self.catalog.travel_in(system)
    }

    pub(crate) fn cruising(
        &self,
        ship: &Ship,
        (system, at_mm): (InternId, [i64; 3]),
        to: Option<InternId>,
    ) -> Cruising<'_> {
        Cruising {
            catalog: &self.catalog,
            ship: ship.class,
            galaxy_ms: self.galaxy_ms,
            system,
            at_mm,
            target: to,
        }
    }

    /// The drive of a ship without any works as usual.
    fn departure(&self, ship: &Ship, from: Spot, to: InternId) -> Departure<'_> {
        Departure {
            catalog: &self.catalog,
            ship: ship.class,
            galaxy_ms: self.galaxy_ms,
            from,
            to,
            drive: ship.jump_time.unwrap_or(1.0),
        }
    }

    /// A ship of the vehicle `ship` that arrives at a body or a station, or leaves it.
    pub(crate) fn arrival(&self, ship: InternId, at: InternId, ships_there: usize) -> Arrival<'_> {
        Arrival {
            catalog: &self.catalog,
            ship,
            galaxy_ms: self.galaxy_ms,
            at,
            ships_there,
            most_ships: self.most_ships as usize,
        }
    }

    /// Whether a ship at `spot` may set out for `goal`. The answer is the exact goal and how
    /// long the ship has to charge, in milliseconds.
    fn plan(&self, spot: Spot, ship: &Ship, goal: Goal) -> Result<(Goal, JumpPlan), Refusal> {
        match goal {
            Goal::Cruise(to) => {
                let Spot::In { system, at_mm } = spot else {
                    return Err(Refusal::NoWay);
                };
                let rules = self.catalog.travel_in(system).ok_or(Refusal::NoWay)?;
                let to = to.map(|to| self.in_system(system, to)).transpose()?;
                let ask = self.cruising(ship, (system, at_mm), to);
                if to.is_some_and(|to| self.is_there(rules, &ask, to)) {
                    return Err(Refusal::NoSuchPlace);
                }
                if rules.cruise_m_s(&ask).is_none() {
                    let near = ask.nearest().ok_or(Refusal::NotNow)?;
                    return Err(Refusal::TooClose(near.1));
                }
                let time = JumpPlan {
                    charge_ms: rules.cruise_charge_ms(&ask),
                    jump_ms: 0,
                    stages: 0,
                };
                Ok((Goal::Cruise(to), time))
            }
            Goal::Jump(to) => {
                let to = self.catalog.arrival_at(to).ok_or(Refusal::NoSuchPlace)?;
                if !self.can_jump(ship, spot, to) {
                    return Err(Refusal::NoDrive);
                }
                let rules = self.rules(spot, Some(to)).ok_or(Refusal::NoWay)?;
                let departure = self.departure(ship, spot, to);
                let plan = rules.plans(&departure)?;
                // Who flies into a gate comes out of the other one.
                let to = departure.gate_end().unwrap_or(to);
                Ok((Goal::Jump(to), plan))
            }
            Goal::Land(to) => {
                let site = self.landing_at(to).ok_or(Refusal::NoSuchPlace)?;
                Ok((Goal::Land(site), self.plan_landing(spot, ship, site)?))
            }
            // The ship is in space already.
            Goal::Launch => Err(Refusal::NotNow),
        }
    }

    /// Whether a ship at `spot` has what it needs for a jump to `to`. A gate takes along every
    /// ship. A ship that never had a drive can only be between the stars because something pulled
    /// it out of the way through a gate, and it goes on from there.
    fn can_jump(&self, ship: &Ship, spot: Spot, to: InternId) -> bool {
        ship.jump_time.is_some()
            || self.departure(ship, spot, to).gate().is_some()
            || matches!(spot, Spot::Between(_)) && !ship.has_jump_drive
    }

    /// The body or the station `to` when it is one of `system`.
    fn in_system(&self, system: InternId, to: InternId) -> Result<InternId, Refusal> {
        let to = self.catalog.arrival_at(to).ok_or(Refusal::NoSuchPlace)?;
        let place = self.catalog.place(to).ok_or(Refusal::NoSuchPlace)?;
        match place.system == system {
            true => Ok(to),
            false => Err(Refusal::NoSuchPlace),
        }
    }

    /// Whether a ship is as close to `to` as a flight there brings it.
    fn is_there(&self, rules: &TravelDef, ship: &Cruising<'_>, to: InternId) -> bool {
        let far_m = rules.arrives_m(&self.arrival(ship.ship, to, 0));
        ship.away_m(to).is_none_or(|away_m| away_m <= far_m)
    }

    /// How far the place nearest to a ship has moved in the last `msec` milliseconds. A ship
    /// on a fast flight moves along with it. Otherwise a station, which goes around its star
    /// at 30 kilometres per second, would run away from a ship that slows down in front of
    /// it.
    fn moved(&self, ship: &Cruising<'_>, msec: u64) -> Place {
        let ways = ship.nearest().and_then(|(_, by)| {
            let before = self.galaxy_ms.checked_sub(msec)?;
            let at = |galaxy_ms| self.catalog.place_mm(by, galaxy_ms);
            Some((at(before)?, at(self.galaxy_ms)?))
        });
        ways.map_or([0; 3], |(before, now)| {
            std::array::from_fn(|axis| now[axis] - before[axis])
        })
    }

    /// Where a ship is seen from the zone that it belongs to.
    fn origin_at(&self, system: InternId, at_mm: [i64; 3]) -> (Origin, Place) {
        let by = self.catalog.moves_with(system, at_mm, self.galaxy_ms);
        by.and_then(|by| {
            let middle = self.catalog.place_mm(by, self.galaxy_ms)?;
            let rel: Place = std::array::from_fn(|axis| at_mm[axis] - middle[axis]);
            let is_near = rel.iter().all(|part| part.abs() < REACH_MM);
            is_near.then_some((Origin::At(by), rel))
        })
        .unwrap_or((Origin::In { system, at_mm }, [0; 3]))
    }
}

fn unit(way: DVec3) -> Option<DVec3> {
    let length = dot(way, way).sqrt();
    (length > 0.0 && length.is_finite()).then(|| way.map(|part| part / length))
}

/// `frame`'s axes turned about Z, so that a nose that points along `nose` points along
/// `way` instead, as well as that is possible without a tilt.
fn faced(rot: DetQuat, nose: DVec3, way: DVec3) -> DetQuat {
    let level = |v: DVec3| v[0] * v[0] + v[1] * v[1];
    if level(nose) < 1.0e-6 || level(way) < 1.0e-6 {
        return rot;
    }
    let cos = nose[0] * way[0] + nose[1] * way[1];
    let sin = nose[0] * way[1] - nose[1] * way[0];
    let [half_sin, half_cos] = craft_travel::half_turn(cos, sin);
    DetQuat::about([0.0, 0.0, 1.0], half_sin, half_cos).after(rot)
}

impl Universe {
    /// The time of the galaxy, in milliseconds. The planets move by it. It goes on with the
    /// clock of the game.
    pub fn galaxy_ms(&self) -> u64 {
        self.campaign_ms()
            .saturating_add_signed(self.space.journeys.ahead_ms)
    }

    /// The time of the campaign, in milliseconds. It is the time that was played, and the time
    /// that the players skipped with a rest or a wait.
    pub fn campaign_ms(&self) -> u64 {
        let campaign = self.campaign();
        let skipped_ms = campaign.scripts.mods.skipped_ms;
        campaign.clock.time_ms.saturating_add(skipped_ms)
    }

    /// The host sets this before the first tick. Without that the galaxy's time begins with
    /// the game.
    pub fn set_galaxy_ms(&mut self, galaxy_ms: u64) {
        let now = self.campaign_ms();
        self.space.journeys.ahead_ms = galaxy_ms.wrapping_sub(now) as i64;
    }

    /// Says what the origin of the universe is. The cells around it, which are those of the
    /// first area, are close to that place then. Ships cannot travel from there without it.
    pub fn set_home_in_space(&mut self, home: Option<Origin>) {
        match home {
            Some(home) => self.space.journeys.zones.insert(0, home),
            None => self.space.journeys.zones.remove(&0),
        };
    }

    /// The place `origin` in the coordinates of the universe. A cell of open space with its
    /// origin close to it is close to that place of the galaxy. The host asks for it when it
    /// makes such a cell, and then makes the cell before the next tick.
    pub fn space_zone(&mut self, origin: Origin) -> [i64; 3] {
        let (zone, rel) = self.space.journeys.zone(origin, [0; 3]);
        let middle = middle_of(zone);
        std::array::from_fn(|axis| middle[axis] + rel[axis])
    }

    /// The zone that the origin of `cell` is in, and how far the origin is from the middle
    /// of the zone, in millimetres. A ship that is on its way is nowhere.
    pub fn place_in_space(&self, cell: CellId) -> Option<(Origin, [i64; 3])> {
        if self.space.journeys.is_on_way(cell) {
            return None;
        }
        let frame = self.frames().get(&cell)?;
        self.seen_in_zone(frame, frame.origin_mm)
    }

    /// What the middle of the zone of `cell` is, and where it is in the universe.
    pub(crate) fn zone_at(&self, cell: CellId) -> Option<(Origin, Place)> {
        let frame = self.frames().get(&cell)?;
        if frame.parent.is_some() || self.space.journeys.is_on_way(cell) {
            return None;
        }
        let (zone, _) = zone_of(frame.origin_mm)?;
        Some((*self.space.journeys.zones.get(&zone)?, middle_of(zone)))
    }

    fn seen_in_zone(&self, frame: &CellFrame, at: Place) -> Option<(Origin, Place)> {
        if frame.parent.is_some() {
            return None;
        }
        let (zone, rel) = zone_of(at)?;
        Some((*self.space.journeys.zones.get(&zone)?, rel))
    }

    /// What happened to travelling ships in the last tick, in the order in which it happened.
    pub fn last_travels(&self) -> &[TravelEvent] {
        &self.travels
    }

    /// Ends the journey of the ship `id` in the next tick, whatever the travel rules say. A
    /// script or a mod can do this. A charge stops, a fast flight ends where the ship is, and
    /// a ship in a jump comes out between the stars. A ship on its way to an area or from one
    /// turns around when the end of this way is in another universe of the server. It is false
    /// for any other ship on such a way, and for one that does not travel.
    ///
    /// A host that records the game records this too (`RecordedCellLifecycle`).
    pub fn interrupt_travel(&mut self, id: SimId) -> bool {
        let travel = self.craft(id).and_then(|craft| craft.travel);
        let ends = match travel {
            Some(way @ Travel::Descent(_)) => self.is_bound_elsewhere(id, &way),
            Some(Travel::Moored(_)) | None => false,
            Some(_) => true,
        };
        if ends {
            self.space.journeys.interrupts.insert(id);
        }
        ends
    }

    /// Whether a ship that has tried to leave for another universe for `waited_ms` gives up
    /// (`interrupt_travel`). So nobody can keep the others on board on their way for ever.
    pub fn gives_up(&mut self, id: SimId, waited_ms: u64) -> bool {
        waited_ms >= self.rules().space.cells.leave_wait_ms && self.interrupt_travel(id)
    }

    fn is_bound_elsewhere(&mut self, id: SimId, way: &Travel) -> bool {
        let sky = self.entity_cell(id).and_then(|cell| self.sky(cell));
        sky.is_some_and(|sky| self.ends_elsewhere(way, &sky).is_some())
    }

    fn interrupt(&mut self, id: SimId) {
        let Some(cell) = self.entity_cell(id) else {
            return;
        };
        let (Some(ship), Some(sky)) = (self.ship(cell, id), self.sky(cell)) else {
            return;
        };
        match ship.travel {
            Some(Travel::Charging { goal, .. }) => self.stop(cell, id, goal),
            Some(Travel::Cruise(cruise)) => self.end_cruise((cell, id), &cruise, &ship, &sky),
            Some(Travel::Jump(jump)) => {
                let now = self.campaign().clock.time_ms;
                let whole = jump.until_ms.saturating_sub(jump.since_ms).max(1);
                let gone = now.saturating_sub(jump.since_ms).min(whole);
                self.pull_out((cell, id), &ship, (&jump, gone, whole), None, &sky);
            }
            Some(way @ Travel::Descent(descent)) if self.ends_elsewhere(&way, &sky).is_some() => {
                let back = Travel::Descent(Descent {
                    is_up: !descent.is_up,
                    until_ms: self.campaign().clock.time_ms,
                    ..descent
                });
                if let Some(cell) = self.cell_mut(cell) {
                    craft_travel::set(&mut cell.sim_mut().world, id, Some(back));
                }
                self.told(
                    id,
                    match descent.is_up {
                        true => TravelStep::Descending(descent.site),
                        false => TravelStep::Launched(descent.site),
                    },
                );
            }
            Some(Travel::Descent(_) | Travel::Moored(_)) | None => {}
        }
    }

    /// The part of a tick in which ships travel. `orders` are those of the players. The
    /// answer is who came into another cell.
    pub(crate) fn travel(&mut self, orders: &[(Seat, TravelOrder)]) -> Vec<CrossingEntry> {
        let mut went = Vec::new();
        for id in std::mem::take(&mut self.space.journeys.interrupts) {
            self.interrupt(id);
        }
        for (seat, order) in orders {
            if let Err(why) = self.obey(*seat, *order) {
                self.refuse(&[*seat], why);
            }
        }
        let clock = self.campaign().clock;
        if !self.space.on || clock.msec == 0 {
            return went;
        }
        // A ship that takes off is in an area until then.
        for cell in self.active_cell_ids() {
            let ships = (self.cell_mut(cell)).map(|cell| craft_travel::travelling(cell.peek()));
            for (id, travel) in ships.into_iter().flatten() {
                match travel {
                    Travel::Charging { goal, until_ms, .. } => {
                        self.charge(cell, id, (goal, until_ms), &mut went);
                    }
                    Travel::Cruise(cruise) => self.fly_on(cell, id, cruise),
                    Travel::Jump(jump) => self.jump_on(cell, id, jump),
                    Travel::Descent(descent) => self.descend((cell, id), descent, &mut went),
                    Travel::Moored(_) => {}
                }
            }
        }
        self.bring_ambushes();
        let before = clock.time_ms.saturating_sub(u64::from(clock.msec));
        if before / LOOKS_MS != clock.time_ms / LOOKS_MS {
            went.extend(self.moor_ships());
            self.forget_journeys();
            self.chart_ships();
        }
        if !self.travels.is_empty() {
            // The insides of the ships that came out go along.
            self.follow_anchors();
        }
        went
    }

    /// Lets go of what no ship needs any longer.
    fn forget_journeys(&mut self) {
        let mut waiting = BTreeSet::new();
        for cell in self.active_cell_ids() {
            let ships = (self.cell_mut(cell)).map(|cell| craft_travel::travelling(cell.peek()));
            let ships = ships.into_iter().flatten();
            // A ship that came from another universe waits in its own cell for its players.
            let waits = |on: &Travel| !matches!(on, Travel::Cruise(_));
            waiting.extend(ships.filter(|(_, on)| waits(on)).map(|(id, _)| id));
        }
        (self.space.waits_told).retain(|ship, _| waiting.contains(ship));
        let own = &mut self.space.journeys;
        own.berths.retain(|ship, _| waiting.contains(ship));
        let used: BTreeSet<u32> = (self.frames().values())
            .filter(|frame| frame.parent.is_none())
            .filter_map(|frame| Some(zone_of(frame.origin_mm)?.0))
            .collect();
        // A ship on its way can be removed or destroyed. Its cell is one like all others then, so
        // that the ships that went along can meet others and leave.
        let on_way: BTreeSet<CellId> = (self.space.journeys.on_way.iter())
            .filter(|(cell, lead)| {
                let is_stored = self.cell(**cell).is_none();
                let is_known = self.frames().contains_key(*cell);
                is_known && (is_stored || self.entity_cell(**lead) == Some(**cell))
            })
            .map(|(cell, _)| *cell)
            .collect();
        let own = &mut self.space.journeys;
        own.zones.retain(|nth, _| *nth == 0 || used.contains(nth));
        own.on_way.retain(|cell, _| on_way.contains(cell));
    }

    pub(crate) fn sky(&self, cell: CellId) -> Option<Sky> {
        Some(Sky {
            catalog: Arc::clone(self.cell(cell)?.sim().level().universe()),
            galaxy_ms: self.galaxy_ms(),
            most_ships: self.rules().space.travel.most_ships,
        })
    }

    pub(crate) fn ship(&mut self, cell: CellId, id: SimId) -> Option<Ship> {
        craft_travel::ship(self.cell_mut(cell)?.peek(), id)
    }

    /// Where something at `at` in `cell` is in the galaxy.
    fn spot(&self, cell: CellId, at: CraftPos, sky: &Sky) -> Option<Spot> {
        let frame = self.frames().get(&cell)?;
        let (origin, rel) = self.seen_in_zone(frame, place(frame, at))?;
        origin.spot(rel, sky)
    }

    /// Where a cell is in the galaxy. `None` for a cell without star systems.
    pub fn in_galaxy(&self, cell: CellId) -> Option<InGalaxy> {
        let (sky, frame) = (self.sky(cell)?, self.frames().get(&cell)?);
        Some(InGalaxy {
            spot: self.spot(cell, CraftPos::default(), &sky),
            rot: frame.rot,
            galaxy_ms: sky.galaxy_ms,
        })
    }

    /// Where the active cells are in the galaxy, for the mods and scripts that ask where a
    /// ship is.
    pub(crate) fn places_for_mods(&self) -> BTreeMap<CellId, CellPlace> {
        let cells = self.active_cell_ids();
        let has_mods = (cells.first().and_then(|cell| self.cell(*cell)))
            .is_some_and(|cell| !cell.sim().world.resource::<Hooks>().mod_ids.is_empty());
        if !has_mods && !cells.iter().any(|cell| self.scripts_know_vehicles(*cell)) {
            return BTreeMap::new();
        }
        let place = |cell: CellId| Some((cell, CellPlace(Some(self.in_galaxy(cell)?))));
        cells.into_iter().filter_map(place).collect()
    }

    /// Whether a script of an active cell can ask about vehicles.
    fn scripts_know_vehicles(&self, cell: CellId) -> bool {
        (self
            .cell(cell)
            .and_then(|cell| cell.sim().level().scripts()))
        .is_some_and(|scripts| scripts.knows_vehicles())
    }

    /// The ship around each active cell that is the inside of one. Only cells whose scripts
    /// know vehicles have an entry.
    pub(crate) fn ships_for_scripts(&self) -> BTreeMap<CellId, OwnShip> {
        let asks = |cell: &CellId| self.scripts_know_vehicles(*cell);
        if !self.active_cell_ids().iter().any(asks) {
            return BTreeMap::new();
        }
        (self.decks().into_iter())
            .filter(|(inside, _)| asks(inside))
            .filter_map(|(inside, ship)| {
                let cell = self.cell(self.entity_cell(ship)?)?;
                let seen = ShipSeen::of(&cell.sim().world, ship)?;
                Some((inside, OwnShip(Some(Arc::new(seen)))))
            })
            .collect()
    }

    pub(crate) fn put_travel(&mut self, cell: CellId, id: SimId, travel: Option<Travel>) {
        if let Some(cell) = self.cell_mut(cell) {
            craft_travel::set(&mut cell.sim_mut().world, id, travel);
        }
    }

    fn point(&mut self, cell: CellId, id: SimId, way: Option<DVec3>) {
        let Some(frame) = self.frames().get(&cell).copied() else {
            return;
        };
        if let Some(cell) = self.cell_mut(cell) {
            let way = way.map(|way| frame.rot.inverse().turn(way).map(|part| part as f32));
            craft_travel::point(&mut cell.sim_mut().world, id, way);
        }
    }

    pub(crate) fn told(&mut self, ship: SimId, what: TravelStep) {
        self.travels.push(TravelEvent { ship, what });
    }

    /// Tells the crew of the ship `id`, which waits above an area, why it cannot land. They are told
    /// each reason once.
    pub(crate) fn tell_waiting(&mut self, (cell, id): (CellId, SimId), why: Refusal) {
        if self.space.waits_told.insert(id, why) != Some(why) {
            let crew: Vec<Seat> = self.crew_of(cell, id).into_iter().collect();
            self.refuse(&crew, why);
        }
    }

    /// Tells the players in `seats` why their ship does not go.
    fn refuse(&mut self, seats: &[Seat], why: Refusal) {
        let homes = self.seat_cells();
        for seat in seats {
            let cell = homes.get(seat).copied().unwrap_or(self.primary_cell());
            if let Some(cell) = self.cell_mut(cell) {
                let mut notices = cell.peek().resource_mut::<Notices>();
                notices.0.push((*seat, Notice::CannotTravel(why)));
            }
        }
    }

    fn obey(&mut self, seat: Seat, order: TravelOrder) -> Result<(), Refusal> {
        if !self.space.on || self.campaign().paused_by.is_some() {
            return Err(Refusal::NotNow);
        }
        let cell = self.seat_cells().get(&seat).copied();
        let cell = cell.ok_or(Refusal::NotNow)?;
        let world = self.cell_mut(cell).ok_or(Refusal::NotNow)?.peek();
        let id = craft_travel::commanded(world, seat).ok_or(Refusal::NotNow)?;
        self.order(cell, id, order)
    }

    /// Sends the ship `id` in `cell` on a journey that a mod wants, or says why it cannot go.
    pub(crate) fn travel_for_mod(
        &mut self,
        cell: CellId,
        id: SimId,
        journey: Journey,
    ) -> Result<(), &'static str> {
        use crate::script::mods::refusals;
        let order = match journey {
            Journey::Stop => TravelOrder::Stop,
            Journey::Cruise(to) => TravelOrder::Go(Goal::Cruise(to)),
            Journey::Jump(system) => TravelOrder::Go(Goal::Jump(system)),
            Journey::Land(site) => TravelOrder::Go(Goal::Land(site)),
            Journey::Launch => TravelOrder::Go(Goal::Launch),
        };
        if !self.space.on || self.campaign().paused_by.is_some() {
            return Err(refusals::NOT_NOW);
        }
        if self.ship(cell, id).is_none() {
            return Err(refusals::VEHICLE);
        }
        self.order(cell, id, order).map_err(|why| match why {
            Refusal::NoSuchPlace => refusals::PLACE,
            Refusal::TooClose(_) => refusals::TOO_CLOSE,
            Refusal::TooFar(_) => refusals::TOO_FAR,
            Refusal::NoWay => refusals::NO_WAY,
            Refusal::NoDrive => refusals::NO_DRIVE,
            Refusal::NotNow => refusals::NOT_NOW,
            Refusal::NoRoom => refusals::ROOM,
            Refusal::NoArea => refusals::PLACE,
        })
    }

    /// Carries out `order` for the ship `id` in `cell`.
    fn order(&mut self, cell: CellId, id: SimId, order: TravelOrder) -> Result<(), Refusal> {
        let is_open = (self.frames().get(&cell)).is_some_and(|frame| self.is_open(frame));
        let leads = (self.space.journeys.on_way.get(&cell)).is_none_or(|lead| *lead == id);
        let ship = self.ship(cell, id).ok_or(Refusal::NotNow)?;
        if !leads || !ship.is_free {
            return Err(Refusal::NotNow);
        }
        if !is_open {
            return self.order_launch((cell, id), &ship, order);
        }
        if let Some(Travel::Moored(site)) = ship.travel {
            return self.cast_off((cell, id), &ship, site, order);
        }
        if let (TravelOrder::Stop, Some(Travel::Descent(descent))) = (order, ship.travel) {
            return self.turn_back((cell, id), descent);
        }
        let sky = self.sky(cell).ok_or(Refusal::NotNow)?;
        let goal = match (order, ship.travel) {
            (_, Some(Travel::Jump(_) | Travel::Descent(_) | Travel::Moored(_)))
            | (TravelOrder::Stop, None) => {
                return Err(Refusal::NotNow);
            }
            (TravelOrder::Stop, Some(Travel::Charging { goal, .. })) => {
                self.stop(cell, id, goal);
                return Ok(());
            }
            (TravelOrder::Stop, Some(Travel::Cruise(cruise))) => {
                self.end_cruise((cell, id), &cruise, &ship, &sky);
                return Ok(());
            }
            (TravelOrder::Go(goal), _) => goal,
        };
        if let (Goal::Cruise(to), Some(Travel::Cruise(cruise))) = (goal, ship.travel) {
            let to = to.map(|to| sky.in_system(cruise.system, to)).transpose()?;
            let cruise = Cruise {
                target: to,
                ..cruise
            };
            self.put_travel(cell, id, Some(Travel::Cruise(cruise)));
            let clears_radii = self.rules().space.travel.clears_radii;
            let way = to.and_then(|to| way_to(&cruise, to, &sky, clears_radii));
            // An order for the helm that was about the old goal ends.
            self.point(cell, id, way);
            return Ok(());
        }
        let spot = match ship.travel {
            Some(Travel::Cruise(cruise)) => Some(Spot::In {
                system: cruise.system,
                at_mm: cruise.at_mm,
            }),
            _ => self.spot(cell, ship.at, &sky),
        };
        let spot = spot.ok_or(Refusal::NoWay)?;
        let (goal, plan) = sky.plan(spot, &ship, goal)?;
        if let Some(Travel::Cruise(cruise)) = ship.travel {
            self.end_cruise((cell, id), &cruise, &ship, &sky);
        }
        let group = self.group(cell, id, goal);
        if !self.is_alone(cell, &group) {
            self.berth(cell, id, &group).ok_or(Refusal::NotNow)?;
        }
        self.begin_charge((cell, id), goal, plan.charge_ms);
        Ok(())
    }

    pub(crate) fn begin_charge(&mut self, (cell, id): (CellId, SimId), goal: Goal, for_ms: u32) {
        let since_ms = self.campaign().clock.time_ms;
        let charging = Travel::Charging {
            goal,
            since_ms,
            until_ms: since_ms + u64::from(for_ms),
        };
        self.put_travel(cell, id, Some(charging));
        self.told(id, TravelStep::Charging(goal));
    }

    /// Ends the charge of a ship. Its berth stays for the next order, without players. A crew
    /// that orders and stops without an end would otherwise make a new cell each time and use up
    /// the cells of all others. `forget_journeys` ends a berth that no order needs again.
    pub(crate) fn stop(&mut self, cell: CellId, id: SimId, goal: Goal) {
        self.put_travel(cell, id, None);
        if let Some(berth) = self.space.journeys.berths.get_mut(&id) {
            berth.seats.clear();
        }
        self.told(id, TravelStep::Stopped(goal));
    }

    /// A ship that waits above an area flies back into space, because its pilot does not want to
    /// wait any longer. It comes out like a ship that took off there. The way down has to be over
    /// before that.
    fn turn_back(&mut self, (cell, id): (CellId, SimId), descent: Descent) -> Result<(), Refusal> {
        let now = self.campaign().clock.time_ms;
        if !descent.waits(now) {
            return Err(Refusal::NotNow);
        }
        // The players on board do not go into the area.
        self.space.journeys.berths.remove(&id);
        let up = Descent {
            is_up: true,
            until_ms: now,
            ..descent
        };
        self.put_travel(cell, id, Some(Travel::Descent(up)));
        Ok(())
    }

    /// The ship `lead` and those of its squad that travel along to `goal`, by rising number.
    /// A ship lands alone, because each ship needs a place of its own in the area.
    fn group(&mut self, cell: CellId, lead: SimId, goal: Goal) -> Vec<SimId> {
        if matches!(goal, Goal::Land(_)) {
            return vec![lead];
        }
        let near_m = self.rules().space.cells.merge_m;
        let squad = (self.cell_mut(cell))
            .map(|cell| craft_travel::squad(cell.peek(), lead, near_m))
            .unwrap_or_else(Vec::new);
        let mut group: Vec<SimId> = std::iter::once(lead).chain(squad).collect();
        group.sort_unstable();
        group.dedup();
        group
    }

    /// Whether nothing is in `cell` but the ships in `group`.
    pub(crate) fn is_alone(&mut self, cell: CellId, group: &[SimId]) -> bool {
        self.loose(cell).iter().all(|id| group.contains(id))
    }

    /// The cell into which the ships in `group` leave from `cell`. There is none when no more
    /// cells can be active. The ships wait for the players who are on board now.
    fn berth(&mut self, cell: CellId, lead: SimId, group: &[SimId]) -> Option<CellId> {
        let frame = self.frames().get(&cell).copied()?;
        let mut ships = Vec::new();
        for id in group {
            ships.push((*id, place(&frame, self.ship(cell, *id)?.at)));
        }
        let (_, at) = *ships.iter().find(|(id, _)| *id == lead)?;
        let seats = self.crews(cell, &ships).into_iter().flatten().collect();
        let home = match self.known_berth(lead) {
            Some(known) => known,
            None => self.new_cell_at(cell, at)?,
        };
        self.keep_berth(lead, home, seats);
        Some(home)
    }

    /// Looks again who is on board of the ship `id`, which charges and has a berth. So the client
    /// of a player who came later gets the cell too, and nobody waits for a player who got out.
    fn count_crew(&mut self, (cell, id): (CellId, SimId), ship: &Ship, goal: Goal) {
        if goal == Goal::Launch {
            self.launch_berth(cell, id, ship);
        } else {
            let group = self.group(cell, id, goal);
            self.berth(cell, id, &group);
        }
    }

    /// Whether the ship `lead` can go from `cell` into `home`, the empty cell that waits for it and
    /// for the others in `group`. That cell comes closer first when one of them has flown out of
    /// its reach since the order.
    pub(crate) fn reaches_berth(
        &mut self,
        (cell, lead): (CellId, SimId),
        group: &[SimId],
        home: CellId,
    ) -> bool {
        let all_reach = (group.iter()).all(|id| self.can_go_with_riders(*id, cell, home));
        if !all_reach && self.loose(home).is_empty() {
            let ship = self.ship(cell, lead);
            let frame = self.frames().get(&cell);
            let at = ship.zip(frame).map(|(ship, frame)| place(frame, ship.at));
            if let Some(at) = at {
                self.move_middle(home, at);
            }
        }
        all_reach || self.can_go_with_riders(lead, cell, home)
    }

    /// The active cell that waits for the ship `id`.
    pub(crate) fn known_berth(&self, id: SimId) -> Option<CellId> {
        let known = self.space.journeys.berths.get(&id)?.cell;
        self.cell(known).is_some().then_some(known)
    }

    /// Remembers that the ship `id` goes to `cell` with the players in `seats`. When it knew the
    /// cell already, other players do not let it wait for longer.
    pub(crate) fn keep_berth(&mut self, id: SimId, cell: CellId, seats: BTreeSet<Seat>) {
        let now_ms = self.campaign().clock.time_ms;
        let berths = &mut self.space.journeys.berths;
        let known = berths.get(&id).filter(|known| known.cell == cell);
        let berth = Berth {
            cell,
            seats,
            since_ms: known.map_or(now_ms, |known| known.since_ms),
        };
        berths.insert(id, berth);
    }

    /// Whether every player on board has the cell that the ship `id` goes to. The ship could
    /// go since `from_ms`. It waits for them, but not for ever. A player who does not have the
    /// cell in open space then counts as one who lost the connection ([`PortalWaits::late`]).
    ///
    /// [`PortalWaits::late`]: crate::PortalWaits::late
    pub(crate) fn crew_has_berth(&mut self, id: SimId, from_ms: u64) -> bool {
        let Some(berth) = self.space.journeys.berths.get(&id) else {
            return true;
        };
        let has = |seat: &Seat| self.waits.ready.contains(&(*seat, berth.cell));
        let waited_ms = (self.campaign().clock.time_ms).saturating_sub(from_ms.max(berth.since_ms));
        let rules = self.rules();
        let most_ms = match self.space.journeys.is_on_way(berth.cell) {
            true => rules.space.cells.handoff_wait_ms,
            false => rules.space.cells.journey_wait_ms,
        };
        if !self.waits.on || berth.seats.iter().all(has) {
            return true;
        }
        if waited_ms < most_ms {
            return false;
        }
        let frame = self.frames().get(&berth.cell);
        if frame.is_some_and(|frame| frame.kind == CellKind::Space) {
            let late = berth.seats.iter().filter(|seat| !has(seat));
            let late: Vec<(Seat, CellId)> = late.map(|seat| (*seat, berth.cell)).collect();
            self.waits.late.extend(late);
        }
        true
    }

    /// The ship `lead` came from another universe while it was on its way. It goes on in the
    /// cell `home`, which is like the cell `like`, with the players in `seats`.
    pub(crate) fn goes_on(
        &mut self,
        (home, lead): (CellId, SimId),
        like: CellId,
        seats: BTreeSet<Seat>,
    ) {
        self.space.note_like(home, like);
        self.space.leave_alone(home);
        self.space.journeys.on_way.insert(home, lead);
        self.keep_berth(lead, home, seats);
    }

    /// Says which star systems and sites the other universes of the server have, each with
    /// the number of that universe. A ship that jumps to one of them, or that lands there or
    /// takes off from there, stays on its way at the end, until the host hands it off
    /// ([`Self::bound_elsewhere`]). The host sets it before the first tick.
    pub fn set_elsewhere(&mut self, places: BTreeMap<InternId, u16>) {
        let own = self.share().nth;
        self.space.elsewhere = places;
        self.space.elsewhere.retain(|_, universe| *universe != own);
    }

    /// The ships that are on their way to a place of another universe, by the numbers of
    /// their cells, each with the number of that universe. The host can hand them off at any
    /// time of their way (`Universe::hand_off`), and the sooner it does it, the more time the
    /// players on board have to connect to the other server.
    pub fn bound_elsewhere(&mut self) -> Vec<(SimId, u16)> {
        let mut bound = Vec::new();
        if self.space.elsewhere.is_empty() {
            return bound;
        }
        for cell in self.active_cell_ids() {
            let Some((lead, sky)) = self.space.journeys.lead(cell).zip(self.sky(cell)) else {
                continue;
            };
            let ships = (self.cell_mut(cell)).map(|cell| craft_travel::travelling(cell.peek()));
            let travel = ships.into_iter().flatten().find(|(id, _)| *id == lead);
            let to = travel.and_then(|(_, travel)| self.ends_elsewhere(&travel, &sky));
            bound.extend(to.map(|to| (lead, to)));
        }
        bound
    }

    /// The universe that has the end of a journey, when it is another one.
    pub(crate) fn ends_elsewhere(&self, travel: &Travel, sky: &Sky) -> Option<u16> {
        let system_of = |place| Some(sky.catalog.place(place)?.system);
        let place = match travel {
            Travel::Jump(jump) => system_of(jump.to)?,
            Travel::Descent(descent) if descent.is_up => {
                system_of(sky.catalog.site(descent.site)?.of)?
            }
            Travel::Descent(descent) => descent.site,
            Travel::Charging { .. } | Travel::Cruise(_) | Travel::Moored(_) => return None,
        };
        self.space.elsewhere.get(&place).copied()
    }

    /// The same for a ship that still charges for the journey.
    pub(crate) fn heads_elsewhere(&self, travel: &Travel, sky: &Sky) -> Option<u16> {
        let place = match travel {
            Travel::Charging { goal, .. } => match goal {
                Goal::Jump(to) => sky.catalog.place(*to)?.system,
                Goal::Land(site) => *site,
                Goal::Cruise(_) | Goal::Launch => return None,
            },
            travel => return self.ends_elsewhere(travel, sky),
        };
        self.space.elsewhere.get(&place).copied()
    }

    /// A tick of a ship that charges.
    fn charge(
        &mut self,
        cell: CellId,
        id: SimId,
        (goal, until_ms): (Goal, u64),
        went: &mut Vec<CrossingEntry>,
    ) {
        let now = self.campaign().clock.time_ms;
        let Some(ship) = self.ship(cell, id) else {
            return;
        };
        let is_able = ship.is_free
            && match goal {
                Goal::Cruise(_) => true,
                Goal::Jump(to) => {
                    ship.jump_time.is_some() || self.goes_without_drive(&ship, cell, to)
                }
                Goal::Land(_) => ship.flies_in_air,
                Goal::Launch => ship.flies_in_space,
            };
        if !is_able {
            return self.stop(cell, id, goal);
        }
        if now < until_ms {
            // Somebody can come on board meanwhile, or get out.
            let before = now.saturating_sub(u64::from(self.campaign().clock.msec));
            if before / LOOKS_MS != now / LOOKS_MS && self.known_berth(id).is_some() {
                self.count_crew((cell, id), &ship, goal);
            }
            return;
        }
        let left = match goal {
            Goal::Launch => self.launch((cell, id), &ship, until_ms, went),
            _ => self.leave(cell, id, &ship, (goal, until_ms), went),
        };
        if let Err(why) = left {
            let seats = (self.cell_mut(cell))
                .map(|cell| craft_travel::commanders(cell.peek(), id))
                .unwrap_or_else(Vec::new);
            self.stop(cell, id, goal);
            self.refuse(&seats, why);
        }
    }

    /// Whether the ship in `cell` can jump to `to` although it has no drive that works.
    fn goes_without_drive(&self, ship: &Ship, cell: CellId, to: InternId) -> bool {
        let spot = (self.sky(cell)).and_then(|sky| Some((self.spot(cell, ship.at, &sky)?, sky)));
        spot.is_some_and(|(spot, sky)| sky.can_jump(ship, spot, to))
    }

    /// Sends a ship that has charged on its way. It waits as long as a player on board does
    /// not have the cell for it, but not for ever.
    fn leave(
        &mut self,
        cell: CellId,
        id: SimId,
        ship: &Ship,
        (goal, until_ms): (Goal, u64),
        went: &mut Vec<CrossingEntry>,
    ) -> Result<(), Refusal> {
        let now = self.campaign().clock.time_ms;
        let sky = self.sky(cell).ok_or(Refusal::NotNow)?;
        // The ship has flown on since the order.
        let spot = self.spot(cell, ship.at, &sky).ok_or(Refusal::NoWay)?;
        let (goal, plan) = sky.plan(spot, ship, goal)?;
        let group = self.group(cell, id, goal);
        let mut home = cell;
        if !self.is_alone(cell, &group) {
            home = self.berth(cell, id, &group).ok_or(Refusal::NotNow)?;
            if !self.crew_has_berth(id, until_ms) {
                return Ok(());
            }
            if !self.reaches_berth((cell, id), &group, home) {
                return Err(Refusal::NotNow);
            }
            went.extend(self.send(&group, cell, home));
        }
        let frame = self.frames().get(&home).copied();
        let frame = frame.ok_or(Refusal::NotNow)?;
        let travel = match (goal, spot) {
            (Goal::Cruise(target), Spot::In { system, at_mm }) => Travel::Cruise(Cruise {
                system,
                at_mm,
                vel_mm_s: (frame.rot.turn(ship.vel.map(f64::from)))
                    .map(|part| (part * 1_000.0).round() as i64),
                target,
            }),
            (Goal::Cruise(_), Spot::Between(_)) => return Err(Refusal::NoWay),
            (Goal::Jump(to), from) => Travel::Jump(Jump {
                to,
                from: match from {
                    Spot::In { system, .. } => system,
                    Spot::Between(_) => InternId::NONE,
                },
                from_km: from.galaxy_km(&sky.catalog).ok_or(Refusal::NoWay)?,
                since_ms: now,
                until_ms: now + u64::from(plan.jump_ms),
                stages: plan.stages,
                passed: 0,
            }),
            (Goal::Land(site), _) => Travel::Descent(Descent {
                site,
                is_up: false,
                until_ms: now + u64::from(plan.jump_ms),
            }),
            (Goal::Launch, _) => return Err(Refusal::NotNow),
        };
        self.set_out((home, id), &group, travel);
        match travel {
            Travel::Cruise(cruise) => {
                if let Some(target) = cruise.target {
                    let clears_radii = self.rules().space.travel.clears_radii;
                    self.point(home, id, way_to(&cruise, target, &sky, clears_radii));
                }
                self.told(id, TravelStep::Started(cruise.target));
            }
            Travel::Jump(jump) => self.told(id, TravelStep::Entered(jump.to)),
            Travel::Descent(descent) => self.told(id, TravelStep::Descending(descent.site)),
            Travel::Charging { .. } | Travel::Moored(_) => {}
        }
        Ok(())
    }

    /// The ships in `group` rest in `home` from now on, and `lead` is on its way there.
    pub(crate) fn set_out(&mut self, (home, lead): (CellId, SimId), group: &[SimId], on: Travel) {
        if let Some(cell) = self.cell_mut(home) {
            let world = &mut cell.sim_mut().world;
            craft_travel::halt(world, group);
            for other in group {
                craft_travel::set(world, *other, (*other == lead).then_some(on));
            }
        }
        for other in group {
            self.space.journeys.berths.remove(other);
            self.space.journeys.ambushes.remove(other);
        }
        self.space.leave_alone(home);
        self.space.journeys.on_way.insert(home, lead);
    }

    /// The ship `id` has left `cell`, in which it was on its way.
    pub(crate) fn arrived(&mut self, cell: CellId, id: SimId) {
        self.space.journeys.on_way.remove(&cell);
        self.space.journeys.berths.remove(&id);
        self.space.waits_told.remove(&id);
    }

    /// A tick of a fast flight.
    fn fly_on(&mut self, cell: CellId, id: SimId, mut cruise: Cruise) {
        let clock = self.campaign().clock;
        let (Some(ship), Some(sky)) = (self.ship(cell, id), self.sky(cell)) else {
            return;
        };
        let Some(frame) = self.frames().get(&cell).copied() else {
            return;
        };
        let rules = sky.catalog.travel_in(cruise.system);
        let ask = sky.cruising(&ship, (cruise.system, cruise.at_mm), cruise.target);
        let is_there = |to| rules.is_some_and(|rules| sky.is_there(rules, &ask, to));
        let top_m_s = rules.and_then(|rules| rules.cruise_m_s(&ask));
        let is_over = !ship.is_free || cruise.target.is_some_and(is_there);
        let (Some(rules), Some(top_m_s), false) = (rules, top_m_s, is_over) else {
            return self.end_cruise((cell, id), &cruise, &ship, &sky);
        };
        let seconds = f64::from(clock.msec) / 1_000.0;
        let settle_s = f64::from(rules.cruise_settle_s());
        let share = match seconds < settle_s {
            true => seconds / settle_s,
            false => 1.0,
        };
        let nose = frame.rot.turn(ship.rot.turn([1.0, 0.0, 0.0]));
        let speed = top_m_s * 1_000.0 * f64::from(ship.pace);
        let along = sky.moved(&ask, u64::from(clock.msec));
        for axis in 0..3 {
            let vel = cruise.vel_mm_s[axis] as f64;
            let vel = vel + (nose[axis] * speed - vel) * share;
            // Whole numbers lose nothing, however far out the ship is.
            let step = (vel * seconds).round() as i64 + along[axis];
            let is_inside = cruise.at_mm[axis].saturating_add(step).abs() < MAX_ORIGIN_MM;
            if is_inside {
                cruise.at_mm[axis] += step;
            }
            cruise.vel_mm_s[axis] = if is_inside { vel.round() as i64 } else { 0 };
        }
        self.put_travel(cell, id, Some(Travel::Cruise(cruise)));
        let before = clock.time_ms.saturating_sub(u64::from(clock.msec));
        if before / LOOKS_MS != clock.time_ms / LOOKS_MS
            && (ship.is_ordered || ship.is_let_go)
            && let Some(target) = cruise.target
        {
            // A pilot who steered by hand and let go again leaves the ship to find its way.
            let clears_radii = self.rules().space.travel.clears_radii;
            let way = way_to(&cruise, target, &sky, clears_radii);
            self.point(cell, id, way.map(|way| against_drift(way, &cruise)));
        }
    }

    /// The fast flight of the ship `id` ends where it is now.
    pub(crate) fn end_cruise(
        &mut self,
        (cell, id): (CellId, SimId),
        cruise: &Cruise,
        ship: &Ship,
        sky: &Sky,
    ) {
        let (origin, rel) = sky.origin_at(cruise.system, cruise.at_mm);
        let rot = self.frames().get(&cell).map(|frame| frame.rot);
        self.come_out(
            (cell, id),
            ship,
            rot.unwrap_or_else(DetQuat::default),
            (origin, rel),
        );
        if cruise.target.is_some() && ship.is_ordered {
            self.point(cell, id, None);
        }
        let near = match origin {
            Origin::At(place) => Some(place),
            Origin::In { .. } | Origin::Between(_) => None,
        };
        self.told(id, TravelStep::Ended(near));
    }

    /// The ship is no longer on its way. It is `rel` millimetres away from `origin`, and the
    /// axes of its cell are turned by `rot`.
    fn come_out(
        &mut self,
        (cell, id): (CellId, SimId),
        ship: &Ship,
        rot: DetQuat,
        (origin, rel): (Origin, Place),
    ) {
        let (zone, rel) = self.space.journeys.zone(origin, rel);
        let middle = middle_of(zone);
        let away = rot.turn(ship.at.metres());
        if let Some(frame) = self.frames().get(&cell).copied() {
            self.set_frame(CellFrame {
                parent: None,
                origin_mm: std::array::from_fn(|axis| {
                    middle[axis] + rel[axis] - (away[axis] * 1_000.0).round() as i64
                }),
                origin_um: [0; 3],
                rot,
                ..frame
            });
        }
        self.arrived(cell, id);
        self.put_travel(cell, id, None);
    }

    /// A tick of a jump.
    fn jump_on(&mut self, cell: CellId, id: SimId, mut jump: Jump) {
        let clock = self.campaign().clock;
        // Nothing happens to a ship from another universe until its players are here.
        if !self.crew_has_berth(id, jump.until_ms) {
            return;
        }
        let (Some(ship), Some(sky)) = (self.ship(cell, id), self.sky(cell)) else {
            return;
        };
        let from = match jump.from.is_some() {
            // The rules hear only which lane it is.
            true => Spot::In {
                system: jump.from,
                at_mm: [0; 3],
            },
            false => Spot::Between(jump.from_km),
        };
        let parts = u64::from(jump.stages) + 1;
        let whole = jump.until_ms.saturating_sub(jump.since_ms);
        let rules = sky.rules(from, Some(jump.to));
        let mut is_changed = false;
        while jump.passed < jump.stages
            && clock.time_ms >= jump.since_ms + whole * u64::from(jump.passed + 1) / parts
        {
            let nth = jump.passed + 1;
            let stage = Stage {
                jump: sky.departure(&ship, from, jump.to),
                nth,
                of: jump.stages,
            };
            let stream = u64::from(id.0) << 8 | u64::from(nth);
            let mut rng = SimRng::new(self.universe_seed() ^ jump.since_ms.rotate_left(24), stream);
            if rules.is_some_and(|rules| !rules.goes_on(&stage, &mut rng)) {
                let lane = stage.jump.lane();
                let lane = lane.map(|lane| (lane.id, lane.record.ambush.clone()));
                let share = (&jump, u64::from(nth), parts);
                return self.pull_out((cell, id), &ship, share, lane, &sky);
            }
            jump.passed = nth;
            is_changed = true;
        }
        if is_changed {
            self.put_travel(cell, id, Some(Travel::Jump(jump)));
        }
        let before = clock.time_ms.saturating_sub(u64::from(clock.msec));
        let is_first = before < jump.until_ms;
        let is_look = before / LOOKS_MS != clock.time_ms / LOOKS_MS;
        if clock.time_ms >= jump.until_ms && (is_first || is_look) {
            if (self.ends_elsewhere(&Travel::Jump(jump), &sky)).is_some() {
                return;
            }
            match self.appear((cell, id), &ship, (jump.to, false), &sky) {
                Appears::Yes => self.told(id, TravelStep::Exited(jump.to)),
                Appears::Later => {}
                // The place is gone, because the game goes on with other records.
                Appears::Nowhere => {
                    let share = (&jump, u64::from(jump.stages), parts);
                    self.pull_out((cell, id), &ship, share, None, &sky);
                }
            }
        }
    }

    /// Leaves a ship without a goal between the stars.
    pub(crate) fn strand(&mut self, (cell, id): (CellId, SimId), ship: &Ship) {
        let rot = self.frames().get(&cell).map(|frame| frame.rot);
        let there = (Origin::Between([0; 3]), [0; 3]);
        self.come_out(
            (cell, id),
            ship,
            rot.unwrap_or_else(DetQuat::default),
            there,
        );
        self.told(id, TravelStep::Interdicted(None));
    }

    /// The ship comes out of its jump between the stars, after `gone` of `whole` parts of its
    /// way.
    fn pull_out(
        &mut self,
        (cell, id): (CellId, SimId),
        ship: &Ship,
        (jump, gone, whole): (&Jump, u64, u64),
        lane: Option<(InternId, Option<String>)>,
        sky: &Sky,
    ) {
        let to = (sky.catalog.place(jump.to))
            .and_then(|place| Some(sky.catalog.system(place.system)?.record.galaxy_km))
            .unwrap_or(jump.from_km);
        let at = std::array::from_fn(|axis| {
            let (from, to) = (i128::from(jump.from_km[axis]), i128::from(to[axis]));
            (from + (to - from) * i128::from(gone) / i128::from(whole)) as i64
        });
        let rot = self.frames().get(&cell).map(|frame| frame.rot);
        let there = (Origin::Between(at), [0; 3]);
        self.come_out(
            (cell, id),
            ship,
            rot.unwrap_or_else(DetQuat::default),
            there,
        );
        let since_ms = self.campaign().clock.time_ms;
        if let Some((_, Some(fight))) = &lane {
            let fight = InternId::of(fight);
            (self.space.journeys.ambushes).insert(id, Ambush { fight, since_ms });
        }
        self.told(id, TravelStep::Interdicted(lane.map(|(lane, _)| lane)));
    }

    /// The ship comes out of its journey close to the body or the station `to`, unless the
    /// rules let it wait. Its nose points there, or away from there with `is_away`.
    pub(crate) fn appear(
        &mut self,
        (cell, id): (CellId, SimId),
        ship: &Ship,
        (to, is_away): (InternId, bool),
        sky: &Sky,
    ) -> Appears {
        let home = Spot::In {
            system: (sky.catalog.place(to)).map_or(InternId::NONE, |place| place.system),
            at_mm: [0; 3],
        };
        let (Some(rules), Some(way)) = (
            sky.rules(home, None),
            sky.catalog.way_out(to, sky.galaxy_ms),
        ) else {
            return Appears::Nowhere;
        };
        let origin = Origin::At(to);
        let (zone, _) = self.space.journeys.zone(origin, [0; 3]);
        let others: Vec<Place> = (self.ships_in_space().into_iter())
            .filter_map(|at| zone_of(at).filter(|(own, _)| *own == zone))
            .map(|(_, rel)| rel)
            .collect();
        let arrival = |ships: usize| sky.arrival(ship.class, to, ships);
        let far_m = sky.catalog.radius_mm(to) as f64 / 1_000.0 + rules.arrives_m(&arrival(0));
        let out: DVec3 = way.map(|part| part * far_m * 1_000.0);
        let near_m = self.rules().space.cells.split_m;
        let there = |at: Place| {
            others
                .iter()
                .filter(move |other| within(**other, at, near_m))
        };
        let middle = out.map(|part| part.round() as i64);
        if rules.waits(&arrival(there(middle).count())) {
            return Appears::Later;
        }
        let side = unit(cross(way, [0.0, 0.0, 1.0])).unwrap_or([0.0, 1.0, 0.0]);
        let up = cross(way, side);
        let beside = |nth: usize| -> Place {
            let [along, above] = [nth % IN_A_ROW, nth / IN_A_ROW].map(|own| BESIDE_MM * own as f64);
            std::array::from_fn(|axis| {
                (out[axis] + side[axis] * along + up[axis] * above).round() as i64
            })
        };
        let is_free = |at: &Place| {
            let close_m = (BESIDE_MM / 2_000.0) as f32;
            !others.iter().any(|other| within(*other, *at, close_m))
        };
        // A ship is close to two places at most, so one of these is free.
        let mut places = (0..=2 * others.len()).map(beside);
        let at = places.find(is_free).unwrap_or(middle);
        let rot = (self.frames().get(&cell)).map_or(DetQuat::IDENTITY, |frame| frame.rot);
        let nose = rot.turn(ship.rot.turn([1.0, 0.0, 0.0]));
        let ahead = if is_away { way } else { way.map(|part| -part) };
        self.come_out((cell, id), ship, faced(rot, nose, ahead), (origin, at));
        Appears::Yes
    }

    /// Brings the enemies who waited for a ship on its lane.
    fn bring_ambushes(&mut self) {
        let clock = self.campaign().clock;
        let all: Vec<(SimId, Ambush)> = (self.space.journeys.ambushes.iter())
            .map(|(ship, ambush)| (*ship, *ambush))
            .collect();
        for (ship, ambush) in all {
            let until = clock.time_ms.saturating_sub(ambush.since_ms);
            let from = until.saturating_sub(u64::from(clock.msec));
            let cell = self.entity_cell(ship);
            let level = cell.and_then(|cell| self.cell(cell));
            let level = level.map(|cell| cell.sim().level().clone());
            let fight = (level.as_ref()).and_then(|level| level.vehicles().encounter(ambush.fight));
            let (Some(cell), Some(level), Some(fight)) = (cell, &level, fight) else {
                self.space.journeys.ambushes.remove(&ship);
                continue;
            };
            let groups: Vec<_> = fight.coming(from, until).collect();
            if !groups.is_empty()
                && let Some(cell) = self.cell_mut(cell)
            {
                let world = &mut cell.sim_mut().world;
                ship_fight::bring(world, level, &groups, Some(ship));
            }
            let mut groups = fight.record.groups.values();
            if groups.all(|group| group.after_ms() < until) {
                self.space.journeys.ambushes.remove(&ship);
            }
        }
    }
}

/// Where the nose of a ship points that has to fly in the direction `way`. The ship still flies
/// off to one side of it, and its nose points as far to the other side. A flight only follows
/// the nose after a while. A ship that always pointed at its goal would circle it for a long
/// time and arrive with its nose pointing past it.
fn against_drift(way: DVec3, cruise: &Cruise) -> DVec3 {
    let vel = cruise.vel_mm_s.map(|part| part as f64);
    let (speed, along) = (dot(vel, vel).sqrt(), dot(vel, way));
    let nose = std::array::from_fn(|axis| way[axis] * (speed + along) - vel[axis]);
    unit(nose).unwrap_or(way)
}

/// The way from a ship to its goal, along the axes of the system. When a planet, a moon, a
/// star, a station or a point of interest is between the two, it is the way around that one.
fn way_to(cruise: &Cruise, to: InternId, sky: &Sky, clears_radii: f64) -> Option<DVec3> {
    let seen = |place: InternId| -> Option<DVec3> {
        let at = sky.catalog.place_mm(place, sky.galaxy_ms)?;
        let way = |axis: usize| (at[axis] - cruise.at_mm[axis]) as f64;
        Some(std::array::from_fn(way))
    };
    let goal = seen(to)?;
    let far = dot(goal, goal).sqrt();
    let straight = unit(goal)?;
    let places = &sky.catalog.system(cruise.system)?.places;
    let in_way = places
        .iter()
        .filter(|place| **place != to)
        .filter_map(|place| {
            let body = sky.catalog.body(*place);
            if body.is_some_and(|body| matches!(body.record.kind, BodyKind::Belt | BodyKind::Ring))
            {
                return None;
            }
            let hull = body.map_or(0.0, |body| body.record.radius_km * 1.0e6);
            let middle = seen(*place)?;
            let along = dot(middle, straight);
            if along <= 0.0 || along >= far {
                return None;
            }
            // The goal can be closer to it than ships usually come.
            let left: DVec3 = std::array::from_fn(|axis| goal[axis] - middle[axis]);
            let left = dot(left, left).sqrt();
            let clear = hull * clears_radii + CLEARS_MM;
            let clear = if left < clear { left } else { clear };
            let past = dot(middle, middle) - along * along;
            (past < clear * clear).then_some((along, middle, hull, clear))
        });
    let Some((_, middle, hull, clear)) = in_way.reduce(|a, b| if b.0 < a.0 { b } else { a }) else {
        return Some(straight);
    };
    let away = dot(middle, middle).sqrt();
    let Some(down) = unit(middle) else {
        return Some(straight);
    };
    // The way that leads past the side on which the goal is.
    let lean = dot(straight, down);
    let side: DVec3 = std::array::from_fn(|axis| straight[axis] - down[axis] * lean);
    let side = unit(side).filter(|_| lean < 0.999_999).unwrap_or_else(|| {
        // The goal is exactly behind it, so every side is as good as the others.
        let up = if down[2].abs() < 0.9 { 2 } else { 0 };
        let side =
            std::array::from_fn(|axis| f64::from(u8::from(axis == up)) - down[axis] * down[up]);
        unit(side).unwrap_or(straight)
    });
    if away > clear {
        let sin = clear / away;
        let cos = (1.0 - sin * sin).sqrt();
        return unit(std::array::from_fn(|axis| {
            down[axis] * cos + side[axis] * sin
        }));
    }
    // The ship is close already, so it also flies away from there.
    let room = clear - hull;
    let rise = if room > 0.0 {
        (clear - away) / room
    } else {
        1.0
    };
    unit(std::array::from_fn(|axis| side[axis] - down[axis] * rise))
}
