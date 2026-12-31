//! How ships travel from one place of a galaxy to another.
//!
//! The simulation moves the ships, and [`TravelRules`] decides everything else: how
//! fast a ship is on a long flight inside of a star system, whether it may jump to
//! another one, how long that takes, and whether something stops it on the way. kjk
//! comes with the rules `hyperdrive` (crate `space_core`). A project with gates or with
//! blockades adds rules of its own to the engine, and a record of the kind `travel` names
//! them.
//!
//! The host alone asks the rules. They keep nothing between two calls.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;

use record_types::{FieldError, FromRecord, Value, listed};
use sim_core::{InternId, SimRng};
use sim_world::engine::{EngineBuilder, EngineError};
pub use sim_world::travel::Refusal;
use vehicle_api::records::ModelRecord;
use vehicle_api::{Chain, ModelKey, Provided};

use crate::catalog::{LaneDef, UniverseCatalog};
use crate::generator::LIGHT_YEAR_KM;
use crate::records::{BodyKind, LaneKind};

/// The travel rules of every place whose galaxy names no others.
pub const DEFAULT_TRAVEL: &str = "kjk.space:travel/hyperdrive";

/// Where a ship is in the galaxy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spot {
    /// In a star system, so many millimetres from the middle of the system.
    In { system: InternId, at_mm: [i64; 3] },
    /// Between the stars. The place is in kilometres of the galaxy.
    Between([i64; 3]),
}

impl Spot {
    /// The place in the galaxy, in kilometres. There is none in a system that no record
    /// describes.
    pub fn galaxy_km(&self, catalog: &UniverseCatalog) -> Option<[i64; 3]> {
        match self {
            Self::In { system, .. } => Some(catalog.system(*system)?.record.galaxy_km),
            Self::Between(at) => Some(*at),
        }
    }
}

/// A ship that wants to jump.
#[derive(Clone, Copy)]
pub struct Departure<'a> {
    pub catalog: &'a UniverseCatalog,
    /// The record of its vehicle.
    pub ship: InternId,
    pub galaxy_ms: u64,
    pub from: Spot,
    /// The body or the station where the ship wants to arrive.
    pub to: InternId,
    /// How many times as long as usual a jump with this ship's drive takes.
    pub drive: f32,
}

impl Departure<'_> {
    /// How far the jump is, in light years.
    pub fn light_years(&self) -> Option<f64> {
        let to = self.catalog.place(self.to)?.system;
        let to = self.catalog.system(to)?.record.galaxy_km;
        Some(light_years(self.from.galaxy_km(self.catalog)?, to))
    }

    /// The lane that leads from the ship's star system to that of the destination.
    pub fn lane(&self) -> Option<&LaneDef> {
        let Spot::In { system, .. } = self.from else {
            return None;
        };
        let to = self.catalog.place(self.to)?.system;
        (self.catalog.lanes_from(system)).find_map(|(lane, end)| (end == to).then_some(lane))
    }

    /// The gate through which the ship goes, when the lane to its destination is one.
    pub fn gate(&self) -> Option<&LaneDef> {
        (self.lane()).filter(|lane| lane.record.kind == LaneKind::Gate)
    }

    /// The body or the station at the other end, when the ship goes through a gate. There is none
    /// when the lane names only a system there.
    pub fn gate_end(&self) -> Option<InternId> {
        let lane = self.gate()?;
        let to = self.catalog.place(self.to)?.system;
        let end = match lane.systems[1] == to {
            true => &lane.record.to,
            false => &lane.record.from,
        };
        Some(self.catalog.place(InternId::of(end))?.id)
    }
}

/// How far two places of the galaxy are from each other, in light years.
pub(crate) fn light_years(from: [i64; 3], to: [i64; 3]) -> f64 {
    let squared: f64 = (from.iter().zip(to))
        .map(|(from, to)| {
            let away = (i128::from(*from) - i128::from(to)) as f64 / LIGHT_YEAR_KM as f64;
            away * away
        })
        .sum();
    squared.sqrt()
}

/// What the rules say about a jump that is allowed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JumpPlan {
    /// How long the drive charges before the jump.
    pub charge_ms: u32,
    /// How long the ship is on its way.
    pub jump_ms: u32,
    /// How often the rules are asked on the way whether the ship goes on
    /// ([`TravelRules::goes_on`]). The moments divide the jump into parts of the same
    /// length.
    pub stages: u8,
}

/// A ship that flies fast through a star system.
#[derive(Clone, Copy)]
pub struct Cruising<'a> {
    pub catalog: &'a UniverseCatalog,
    /// The record of its vehicle.
    pub ship: InternId,
    pub galaxy_ms: u64,
    pub system: InternId,
    pub at_mm: [i64; 3],
    /// Where the ship flies to, when the pilot chose a place.
    pub target: Option<InternId>,
}

impl Cruising<'_> {
    /// How far the ship is from the surface of the nearest body, or from the nearest
    /// station or point of interest, in metres, and which one that is. It is less than 0 inside of a body.
    /// Belts and rings do not count.
    pub fn nearest(&self) -> Option<(f64, InternId)> {
        (self.catalog.system(self.system)?.places.iter())
            .filter_map(|id| Some((self.away_m(*id)?, *id)))
            .reduce(|a, b| if b.0 < a.0 { b } else { a })
    }

    /// How far the ship is from the surface of `place`, in metres.
    pub fn away_m(&self, place: InternId) -> Option<f64> {
        let radius_m = match self.catalog.body(place) {
            Some(body) if matches!(body.record.kind, BodyKind::Belt | BodyKind::Ring) => {
                return None;
            }
            Some(body) => body.record.radius_km * 1_000.0,
            None => 0.0,
        };
        let at = self.catalog.place_mm(place, self.galaxy_ms)?;
        let squared: f64 = (at.iter().zip(self.at_mm))
            .map(|(a, b)| {
                let way = (i128::from(*a) - i128::from(b)) as f64 / 1_000.0;
                way * way
            })
            .sum();
        Some(squared.sqrt() - radius_m)
    }
}

/// A ship in a jump, at one of its stages.
#[derive(Clone, Copy)]
pub struct Stage<'a> {
    pub jump: Departure<'a>,
    /// The number of the stage. The first one is 1.
    pub nth: u8,
    /// How many there are.
    pub of: u8,
}

/// A ship at the end of its jump or of its flight, or one that takes off.
#[derive(Clone, Copy)]
pub struct Arrival<'a> {
    pub catalog: &'a UniverseCatalog,
    /// The record of its vehicle.
    pub ship: InternId,
    pub galaxy_ms: u64,
    /// The body or the station where it arrives, or that it leaves.
    pub at: InternId,
    /// How many ships are where it would come out.
    pub ships_there: usize,
    /// With so many ships there it waits by the rules of the game (`space.travel.most_ships`).
    pub most_ships: usize,
}

/// Decides how the ships of a galaxy travel.
pub trait TravelRules: Send + Sync {
    /// A permanent name, which a record of the kind `travel` has in its field `model`.
    fn id(&self) -> &'static str;

    /// The numbers that a record can give the rules.
    fn keys(&self) -> &'static [ModelKey] {
        &[]
    }

    /// Whether the ship may jump, and how long that takes.
    fn plans(&self, numbers: &[f32], ask: &Departure<'_>) -> Result<JumpPlan, Refusal>;

    /// Whether the ship goes on with its jump at this stage. When it does not, it comes out
    /// between the stars, where it is now.
    fn goes_on(&self, numbers: &[f32], stage: &Stage<'_>, rng: &mut SimRng) -> bool;

    /// How long the engines charge until a ship can fly fast through its star system.
    fn cruise_charge_ms(&self, numbers: &[f32]) -> u32;

    /// How fast a ship can fly where it is now, in metres per second. A ship that is too
    /// close to something gets no number and returns to its usual speed.
    fn cruise_m_s(&self, numbers: &[f32], ship: &Cruising<'_>) -> Option<f64>;

    /// How long it takes a ship on a long flight to get close to another speed, in seconds.
    fn cruise_settle_s(&self, numbers: &[f32]) -> f32;

    /// How far from the surface a ship comes out, in metres.
    fn arrives_m(&self, numbers: &[f32], ask: &Arrival<'_>) -> f64;

    /// Whether the ship has to wait before it comes out, because too much is going on
    /// there. It is asked again every second.
    fn waits(&self, numbers: &[f32], ask: &Arrival<'_>) -> bool;

    /// Whether a ship may fly from where it is to an area of the body or of the station
    /// `of`. The answer is how long it prepares for that, in milliseconds.
    fn lands(&self, numbers: &[f32], ship: &Cruising<'_>, of: InternId) -> Result<u32, Refusal>;

    /// How long a ship prepares before it leaves an area for space, in milliseconds.
    fn launch_ms(&self, numbers: &[f32]) -> u32;
}

/// What the engine wants to know about the travel of a ship.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TravelQuestion {
    /// Whether the ship may jump. The answer has the times and the stages.
    Jump,
    /// Whether the ship goes on with its jump. When it is refused, the ship comes out between
    /// the stars. `chance` is a random number from 0 to 1 for this stage.
    Stage { nth: u8, of: u8, chance: f32 },
    /// How long the engines charge before a fast flight.
    Charge,
    /// How fast the ship can fly where it is now, in metres per second. When it is refused,
    /// the ship returns to its usual speed.
    Cruise,
    /// How far from the surface the ship comes out, in metres.
    Arrive,
    /// Whether the ship can come out where so many ships are already. When it is refused, it
    /// waits, and the question comes again a second later.
    Wait { ships: usize },
    /// Whether the ship may fly down to an area. The answer has how long it prepares.
    Land,
    /// How long the ship prepares before it leaves an area for space.
    Launch,
}

/// A question about a ship, for the mods that change the travel rules.
#[derive(Debug, Clone, Copy)]
pub struct TravelAsk<'a> {
    pub catalog: &'a UniverseCatalog,
    pub what: TravelQuestion,
    /// The record of the ship's vehicle.
    pub ship: InternId,
    pub galaxy_ms: u64,
    /// The star system where the ship is. There is none between the stars.
    pub system: InternId,
    /// The body or the station that the ship flies to, that it arrives at or that it leaves,
    /// if there is one.
    pub place: InternId,
    /// The star system of that place.
    pub place_system: InternId,
    /// The lane of a jump.
    pub lane: InternId,
    /// How far a jump is.
    pub light_years: f32,
    /// How many times as long as usual a jump with this ship's drive takes.
    pub drive: f32,
    /// How far the ship is from the surface of the nearest place in its star system, in
    /// metres, and which one that is.
    pub near: Option<(f64, InternId)>,
}

impl TravelAsk<'_> {
    /// Whether the question is about one of the records `claimed`: the ship, a star system, the
    /// place or the lane.
    pub fn concerns(&self, claimed: &BTreeSet<InternId>) -> bool {
        let of = [
            self.ship,
            self.system,
            self.place,
            self.place_system,
            self.lane,
        ];
        of.iter().any(|id| claimed.contains(id))
    }
}

/// The answer to a question about travel. Which of the numbers count follows from the question.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TravelAnswer {
    pub refusal: Option<Refusal>,
    /// How long the ship charges or prepares.
    pub charge_ms: u32,
    /// How long a jump takes.
    pub way_ms: u32,
    /// How often the ship is asked on the way whether it goes on.
    pub stages: u8,
    /// The speed or the distance.
    pub number: f64,
}

/// No ship charges for longer than this.
const LONGEST_CHARGE_MS: u32 = 60 * 60 * 1_000;

/// No jump takes longer than this.
const LONGEST_JUMP_MS: u32 = 30 * 24 * 60 * 60 * 1_000;

/// The most stages of a jump.
const MOST_STAGES: u8 = 100;

/// The largest distance in metres, and the largest speed in metres per second.
const MOST_NUMBER: f64 = 1.0e12;

impl TravelAnswer {
    /// Whether the engine can use the answer to `what`.
    pub fn is_sound(&self, what: TravelQuestion) -> bool {
        let is_number = (0.0..=MOST_NUMBER).contains(&self.number);
        let is_time = self.charge_ms <= LONGEST_CHARGE_MS;
        let is_jump = (1..=LONGEST_JUMP_MS).contains(&self.way_ms) && self.stages <= MOST_STAGES;
        if self.refusal.is_some() {
            return true;
        }
        match what {
            TravelQuestion::Jump => is_time && is_jump,
            TravelQuestion::Charge | TravelQuestion::Land | TravelQuestion::Launch => is_time,
            TravelQuestion::Cruise => is_number && self.number > 0.0,
            TravelQuestion::Arrive => is_number,
            TravelQuestion::Stage { .. } | TravelQuestion::Wait { .. } => true,
        }
    }
}

/// Changes the answers of the travel rules. Mods can have such changes ([`Chain`]).
///
/// The answer may follow only from the question, because the engine asks the same thing again
/// after a load. The traffic asks for a whole flight at once and keeps the result for an hour.
pub trait TravelChange: Send + Sync {
    /// Changes `answer`, which is what the rules and the mods before this one say. An answer
    /// that is not sound ([`TravelAnswer::is_sound`]) does not count.
    fn change(&self, ask: &TravelAsk<'_>, answer: &mut TravelAnswer);
}

fn changed(
    changes: &Chain<dyn TravelChange>,
    ask: TravelAsk<'_>,
    mut answer: TravelAnswer,
) -> TravelAnswer {
    changes.each(
        (&[ask], std::slice::from_mut(&mut answer)),
        TravelAsk::concerns,
        |one, asks, answers| {
            for (ask, answer) in asks.iter().zip(answers) {
                let mut next = *answer;
                one.does.change(ask, &mut next);
                if next.is_sound(ask.what) {
                    *answer = next;
                }
            }
        },
    );
    answer
}

/// The travel rules of an engine by their names, and the mods that change what they say.
#[derive(Clone, Default)]
pub struct TravelRegistry {
    rules: BTreeMap<&'static str, Arc<dyn TravelRules>>,
    changes: Chain<dyn TravelChange>,
}

impl TravelRegistry {
    pub fn get(&self, id: &str) -> Option<&Arc<dyn TravelRules>> {
        self.rules.get(id)
    }

    pub fn ids(&self) -> impl Iterator<Item = &'static str> {
        self.rules.keys().copied()
    }

    /// Adds a mod that changes what the travel rules say.
    pub fn add_change(&mut self, change: Provided<dyn TravelChange>) -> Result<(), EngineError> {
        self.changes.add("the travel rules", change)
    }
}

/// Adds travel rules to an engine.
pub trait TravelEngine {
    fn travel_rules(&mut self, rules: impl TravelRules + 'static) -> Result<(), EngineError>;

    /// Changes what the travel rules say.
    fn travel_change(&mut self, change: Provided<dyn TravelChange>) -> Result<(), EngineError>;
}

impl TravelEngine for EngineBuilder {
    fn travel_rules(&mut self, rules: impl TravelRules + 'static) -> Result<(), EngineError> {
        let id = rules.id();
        let registry = self.registry::<TravelRegistry>();
        if registry.rules.contains_key(id) {
            return Err(EngineError::Twice {
                what: "travel rules",
                id: id.to_string(),
            });
        }
        registry.rules.insert(id, Arc::new(rules));
        Ok(())
    }

    fn travel_change(&mut self, change: Provided<dyn TravelChange>) -> Result<(), EngineError> {
        self.registry::<TravelRegistry>().add_change(change)
    }
}

/// Travel rules with the numbers of a record.
#[derive(Clone)]
pub struct TravelDef {
    pub id: InternId,
    /// The id of the record as a text.
    pub name: String,
    rules: Arc<dyn TravelRules>,
    /// In the order of the keys of the rules.
    numbers: Box<[f32]>,
    changes: Chain<dyn TravelChange>,
}

impl TravelDef {
    pub(crate) fn read(
        id: InternId,
        name: &str,
        value: &Value,
        registry: &TravelRegistry,
    ) -> Result<Self, FieldError> {
        let record = ModelRecord::read(value, "")?;
        let rules = registry.get(&record.model).ok_or_else(|| {
            let ids: Vec<&str> = registry.ids().collect();
            let says = match ids.is_empty() {
                true => "This program has no travel rules".to_string(),
                false => format!("The rules are {}", listed(&ids)),
            };
            FieldError::new(
                "model",
                format!("there are no travel rules `{}`. {says}", record.model),
            )
        })?;
        Ok(Self {
            id,
            name: name.to_string(),
            numbers: vehicle_api::numbers(&record, rules.keys())?.into(),
            rules: Arc::clone(rules),
            changes: registry.changes.clone(),
        })
    }

    pub fn plans(&self, ask: &Departure<'_>) -> Result<JumpPlan, Refusal> {
        let plan = self.rules.plans(&self.numbers, ask);
        if self.changes.is_empty() {
            return plan;
        }
        let known = plan.map_or_else(
            |refusal| TravelAnswer {
                refusal: Some(refusal),
                ..TravelAnswer::default()
            },
            |plan| TravelAnswer {
                charge_ms: plan.charge_ms,
                way_ms: plan.jump_ms,
                stages: plan.stages,
                ..TravelAnswer::default()
            },
        );
        let answer = changed(&self.changes, jumps(ask, TravelQuestion::Jump), known);
        match answer.refusal {
            Some(refusal) => Err(refusal),
            None => Ok(JumpPlan {
                charge_ms: answer.charge_ms,
                jump_ms: answer.way_ms,
                stages: answer.stages,
            }),
        }
    }

    pub fn goes_on(&self, stage: &Stage<'_>, rng: &mut SimRng) -> bool {
        let goes_on = self.rules.goes_on(&self.numbers, stage, rng);
        if self.changes.is_empty() {
            return goes_on;
        }
        let what = TravelQuestion::Stage {
            nth: stage.nth,
            of: stage.of,
            chance: rng.unit(),
        };
        self.allows(jumps(&stage.jump, what), goes_on)
    }

    /// The answer to a question that can only be allowed or refused.
    fn allows(&self, ask: TravelAsk<'_>, is_allowed: bool) -> bool {
        let known = TravelAnswer {
            refusal: (!is_allowed).then_some(Refusal::NotNow),
            ..TravelAnswer::default()
        };
        changed(&self.changes, ask, known).refusal.is_none()
    }

    /// How long the engines of `ship` charge before a fast flight.
    pub fn cruise_charge_ms(&self, ship: &Cruising<'_>) -> u32 {
        let charge_ms = self.rules.cruise_charge_ms(&self.numbers);
        if self.changes.is_empty() {
            return charge_ms;
        }
        let known = TravelAnswer {
            charge_ms,
            ..TravelAnswer::default()
        };
        let ask = cruises(ship, TravelQuestion::Charge);
        let answer = changed(&self.changes, ask, known);
        answer.refusal.map_or(answer.charge_ms, |_| charge_ms)
    }

    pub fn cruise_m_s(&self, ship: &Cruising<'_>) -> Option<f64> {
        let speed = self.rules.cruise_m_s(&self.numbers, ship);
        if self.changes.is_empty() {
            return speed;
        }
        let ask = cruises(ship, TravelQuestion::Cruise);
        let known = TravelAnswer {
            refusal: match (speed, ask.near) {
                (Some(_), _) => None,
                (None, Some((_, near))) => Some(Refusal::TooClose(near)),
                (None, None) => Some(Refusal::NotNow),
            },
            number: speed.unwrap_or(0.0),
            ..TravelAnswer::default()
        };
        let answer = changed(&self.changes, ask, known);
        answer.refusal.is_none().then_some(answer.number)
    }

    pub fn cruise_settle_s(&self) -> f32 {
        self.rules.cruise_settle_s(&self.numbers)
    }

    pub fn arrives_m(&self, ask: &Arrival<'_>) -> f64 {
        let far_m = self.rules.arrives_m(&self.numbers, ask);
        if self.changes.is_empty() {
            return far_m;
        }
        let known = TravelAnswer {
            number: far_m,
            ..TravelAnswer::default()
        };
        let answer = changed(&self.changes, at_place(ask, TravelQuestion::Arrive), known);
        answer.refusal.map_or(answer.number, |_| far_m)
    }

    pub fn waits(&self, ask: &Arrival<'_>) -> bool {
        let waits = self.rules.waits(&self.numbers, ask);
        if self.changes.is_empty() {
            return waits;
        }
        let what = TravelQuestion::Wait {
            ships: ask.ships_there,
        };
        !self.allows(at_place(ask, what), !waits)
    }

    pub fn lands(&self, ship: &Cruising<'_>, of: InternId) -> Result<u32, Refusal> {
        let time_ms = self.rules.lands(&self.numbers, ship, of);
        if self.changes.is_empty() {
            return time_ms;
        }
        let known = TravelAnswer {
            refusal: time_ms.err(),
            charge_ms: time_ms.unwrap_or(0),
            ..TravelAnswer::default()
        };
        let ship = Cruising {
            target: Some(of),
            ..*ship
        };
        let answer = changed(&self.changes, cruises(&ship, TravelQuestion::Land), known);
        answer.refusal.map_or(Ok(answer.charge_ms), Err)
    }

    /// How long a ship prepares before it leaves the body or the station in `ask`.
    pub fn launch_ms(&self, ask: &Arrival<'_>) -> u32 {
        let charge_ms = self.rules.launch_ms(&self.numbers);
        if self.changes.is_empty() {
            return charge_ms;
        }
        let known = TravelAnswer {
            charge_ms,
            ..TravelAnswer::default()
        };
        let answer = changed(&self.changes, at_place(ask, TravelQuestion::Launch), known);
        answer.refusal.map_or(answer.charge_ms, |_| charge_ms)
    }
}

/// A question about a ship at the place where it arrives or that it leaves.
fn at_place<'a>(ask: &Arrival<'a>, what: TravelQuestion) -> TravelAsk<'a> {
    let system = (ask.catalog.place(ask.at)).map_or(InternId::NONE, |place| place.system);
    TravelAsk {
        catalog: ask.catalog,
        what,
        ship: ask.ship,
        galaxy_ms: ask.galaxy_ms,
        system,
        place: ask.at,
        place_system: system,
        lane: InternId::NONE,
        light_years: 0.0,
        drive: 1.0,
        near: None,
    }
}

/// A question about a ship that flies through a star system.
fn cruises<'a>(ship: &Cruising<'a>, what: TravelQuestion) -> TravelAsk<'a> {
    let goal = ship.target.and_then(|to| ship.catalog.place(to));
    TravelAsk {
        catalog: ship.catalog,
        what,
        ship: ship.ship,
        galaxy_ms: ship.galaxy_ms,
        system: ship.system,
        place: ship.target.unwrap_or(InternId::NONE),
        place_system: goal.map_or(InternId::NONE, |place| place.system),
        lane: InternId::NONE,
        light_years: 0.0,
        drive: 1.0,
        near: ship.nearest(),
    }
}

/// A question about a ship that jumps or wants to.
fn jumps<'a>(jump: &Departure<'a>, what: TravelQuestion) -> TravelAsk<'a> {
    let here = match (jump.from, what) {
        (Spot::In { system, at_mm }, TravelQuestion::Jump) => Some(Cruising {
            catalog: jump.catalog,
            ship: jump.ship,
            galaxy_ms: jump.galaxy_ms,
            system,
            at_mm,
            target: None,
        }),
        _ => None,
    };
    let goal = jump.catalog.place(jump.to);
    TravelAsk {
        catalog: jump.catalog,
        what,
        ship: jump.ship,
        galaxy_ms: jump.galaxy_ms,
        system: match jump.from {
            Spot::In { system, .. } => system,
            Spot::Between(_) => InternId::NONE,
        },
        place: jump.to,
        place_system: goal.map_or(InternId::NONE, |place| place.system),
        lane: jump.lane().map_or(InternId::NONE, |lane| lane.id),
        light_years: jump.light_years().unwrap_or(0.0) as f32,
        drive: jump.drive,
        near: here.and_then(|here| here.nearest()),
    }
}

impl fmt::Debug for TravelDef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TravelDef")
            .field("name", &self.name)
            .field("rules", &self.rules.id())
            .field("numbers", &self.numbers)
            .finish()
    }
}

impl PartialEq for TravelDef {
    fn eq(&self, other: &Self) -> bool {
        (self.id, self.rules.id(), &self.numbers) == (other.id, other.rules.id(), &other.numbers)
    }
}
