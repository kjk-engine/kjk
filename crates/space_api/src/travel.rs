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

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use record_types::{FieldError, FromRecord, Value, listed};
use sim_core::{InternId, SimRng};
use sim_world::engine::{EngineBuilder, EngineError};
pub use sim_world::travel::Refusal;
use vehicle_api::ModelKey;
use vehicle_api::records::ModelRecord;

use crate::catalog::UniverseCatalog;
use crate::generator::LIGHT_YEAR_KM;
use crate::records::BodyKind;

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
    pub fn lane(&self) -> Option<&crate::catalog::LaneDef> {
        let Spot::In { system, .. } = self.from else {
            return None;
        };
        let to = self.catalog.place(self.to)?.system;
        (self.catalog.lanes_from(system)).find_map(|(lane, end)| (end == to).then_some(lane))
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
    pub galaxy_ms: u64,
    pub system: InternId,
    pub at_mm: [i64; 3],
    /// Where the ship flies to, when the pilot chose a place.
    pub target: Option<InternId>,
}

impl Cruising<'_> {
    /// How far the ship is from the surface of the nearest body or from the nearest
    /// station, in metres, and which one that is. It is less than 0 inside of a body.
    /// Belts and rings do not count.
    pub fn nearest(&self) -> Option<(f64, InternId)> {
        (self.catalog.system(self.system)?.places.iter())
            .filter_map(|id| Some((self.away_m(*id)?, *id)))
            .reduce(|a, b| if b.0 < a.0 { b } else { a })
    }

    /// How far the ship is from the surface of `place`, in metres.
    pub fn away_m(&self, place: InternId) -> Option<f64> {
        let radius_m = match (self.catalog.body(place), self.catalog.station(place)) {
            (Some(body), _) if matches!(body.record.kind, BodyKind::Belt | BodyKind::Ring) => {
                return None;
            }
            (Some(body), _) => body.record.radius_km * 1_000.0,
            (None, Some(_)) => 0.0,
            (None, None) => return None,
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

/// A ship at the end of its jump or of its flight.
#[derive(Clone, Copy)]
pub struct Arrival<'a> {
    pub catalog: &'a UniverseCatalog,
    /// The body or the station where it arrives.
    pub at: InternId,
    /// How many ships are where it would come out.
    pub ships_there: usize,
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

/// The travel rules of an engine, by their names.
#[derive(Clone, Default)]
pub struct TravelRegistry(BTreeMap<&'static str, Arc<dyn TravelRules>>);

impl TravelRegistry {
    pub fn get(&self, id: &str) -> Option<&Arc<dyn TravelRules>> {
        self.0.get(id)
    }

    pub fn ids(&self) -> impl Iterator<Item = &'static str> {
        self.0.keys().copied()
    }
}

/// Adds travel rules to an engine.
pub trait TravelEngine {
    fn travel_rules(&mut self, rules: impl TravelRules + 'static) -> Result<(), EngineError>;
}

impl TravelEngine for EngineBuilder {
    fn travel_rules(&mut self, rules: impl TravelRules + 'static) -> Result<(), EngineError> {
        let id = rules.id();
        let registry = self.registry::<TravelRegistry>();
        if registry.0.contains_key(id) {
            return Err(EngineError::Twice {
                what: "travel rules",
                id: id.to_string(),
            });
        }
        registry.0.insert(id, Arc::new(rules));
        Ok(())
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
        })
    }

    pub fn plans(&self, ask: &Departure<'_>) -> Result<JumpPlan, Refusal> {
        self.rules.plans(&self.numbers, ask)
    }

    pub fn goes_on(&self, stage: &Stage<'_>, rng: &mut SimRng) -> bool {
        self.rules.goes_on(&self.numbers, stage, rng)
    }

    pub fn cruise_charge_ms(&self) -> u32 {
        self.rules.cruise_charge_ms(&self.numbers)
    }

    pub fn cruise_m_s(&self, ship: &Cruising<'_>) -> Option<f64> {
        self.rules.cruise_m_s(&self.numbers, ship)
    }

    pub fn cruise_settle_s(&self) -> f32 {
        self.rules.cruise_settle_s(&self.numbers)
    }

    pub fn arrives_m(&self, ask: &Arrival<'_>) -> f64 {
        self.rules.arrives_m(&self.numbers, ask)
    }

    pub fn waits(&self, ask: &Arrival<'_>) -> bool {
        self.rules.waits(&self.numbers, ask)
    }

    pub fn lands(&self, ship: &Cruising<'_>, of: InternId) -> Result<u32, Refusal> {
        self.rules.lands(&self.numbers, ship, of)
    }

    pub fn launch_ms(&self) -> u32 {
        self.rules.launch_ms(&self.numbers)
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
