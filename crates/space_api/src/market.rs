//! Goods, the markets that sell them, and the rules of trade.
//!
//! A record of the kind `market` says what a body or a station buys and sells. How much a
//! market asks, and what a trader does next, comes from an [`EconomyModel`]. kjk comes with
//! the model `market` (crate `space_core`). A project with an economy of its own adds
//! another model to the engine, and a record of the kind `economy` names it.
//!
//! Only the host asks the model. It keeps nothing between two calls.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use record_types::{FieldError, FromRecord, Value, join, listed};
use sim_core::{InternId, SimRng};
use sim_world::engine::{EngineBuilder, EngineError};
use vehicle_api::ModelKey;
use vehicle_api::records::ModelRecord;

use crate::records::{GoodRecord, MarketRecord};

/// The economy of every place whose galaxy names no other one.
pub const DEFAULT_ECONOMY: &str = "kjk.space:economy/market";

/// The most units that a market has room for.
const MOST_STOCK: u32 = 1_000_000_000;

/// Something that markets sell.
#[derive(Debug, Clone, PartialEq)]
pub struct GoodDef {
    pub id: InternId,
    /// The id of the record as a text.
    pub name: String,
    pub record: GoodRecord,
}

/// What a body or a station buys and sells.
#[derive(Debug, Clone, PartialEq)]
pub struct MarketDef {
    pub id: InternId,
    pub name: String,
    /// The body or the station.
    pub at: InternId,
    /// By rising number of the good.
    pub shelves: Vec<ShelfDef>,
}

/// One of the goods of a market.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShelfDef {
    pub good: InternId,
    /// What one unit usually costs, in credits.
    pub price: u32,
    pub stock: u32,
    pub most: u32,
    pub per_hour: i32,
}

impl MarketDef {
    /// Checks a record. The goods are not joined to their records yet.
    pub(crate) fn read(
        id: InternId,
        name: &str,
        record: &MarketRecord,
    ) -> Result<Self, FieldError> {
        let mut shelves = Vec::new();
        for (own, shelf) in &record.goods {
            let field = |field: &str| join(&join("goods", own), field);
            if !(1..=MOST_STOCK).contains(&shelf.most) {
                let says = format!("it is {} and must be 1 to {MOST_STOCK}", shelf.most);
                return Err(FieldError::new(field("most"), says));
            }
            if shelf.stock > shelf.most {
                let says = format!(
                    "the market has {} units and room for only {}",
                    shelf.stock, shelf.most
                );
                return Err(FieldError::new(field("stock"), says));
            }
            shelves.push(ShelfDef {
                good: InternId::of(&shelf.good),
                price: 0,
                stock: shelf.stock,
                most: shelf.most,
                per_hour: shelf.per_hour,
            });
        }
        shelves.sort_by_key(|shelf| shelf.good);
        if let Some(twice) = shelves.windows(2).find(|two| two[0].good == two[1].good) {
            let named =
                |shelf: &&crate::records::ShelfRecord| InternId::of(&shelf.good) == twice[0].good;
            let good = record.goods.values().find(named);
            let good = good.map_or("", |shelf| shelf.good.as_str());
            let says = format!("the market has `{good}` twice");
            return Err(FieldError::new("goods", says));
        }
        Ok(Self {
            id,
            name: name.to_string(),
            at: InternId::NONE,
            shelves,
        })
    }

    pub fn shelf(&self, good: InternId) -> Option<&ShelfDef> {
        let at = self.shelves.binary_search_by_key(&good, |shelf| shelf.good);
        Some(&self.shelves[at.ok()?])
    }
}

/// How much of a good a market has at one moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shelf {
    pub good: InternId,
    /// What one unit usually costs, in credits.
    pub price: u32,
    /// How many units there are. A market that makes goods can have a part of one.
    pub stock: f64,
    /// How many units it has room for.
    pub most: f64,
}

/// A place where a trader can go next.
#[derive(Debug, Clone, PartialEq)]
pub struct Offer {
    /// The body or the station.
    pub at: InternId,
    /// How long the way there takes, in seconds.
    pub way_s: f64,
    /// By rising number of the good.
    pub shelves: Vec<Shelf>,
}

impl Offer {
    pub fn shelf(&self, good: InternId) -> Option<&Shelf> {
        let at = self.shelves.binary_search_by_key(&good, |shelf| shelf.good);
        Some(&self.shelves[at.ok()?])
    }
}

/// A trader at a market who is about to leave.
#[derive(Clone, Copy)]
pub struct Trader<'a> {
    /// What the market here has. A trader who is at no market finds nothing.
    pub here: &'a [Shelf],
    /// The other places that the trader can go to.
    pub others: &'a [Offer],
    /// How many units the ships carry at most.
    pub hold: u32,
    pub credits: i64,
    /// What is still aboard, because the market here did not want it.
    pub cargo: Option<(InternId, u32)>,
    /// How long a stay at a place takes, in seconds.
    pub stay_s: f64,
}

/// What a trader does next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Deal {
    /// What the trader buys here. Nobody buys anything who has something aboard.
    pub buys: Option<(InternId, u32)>,
    /// Where the trader goes. It is one of [`Trader::others`].
    pub to: InternId,
}

/// Decides how trade works.
pub trait EconomyModel: Send + Sync {
    /// A permanent name, which a record of the kind `economy` has in its field `model`.
    fn id(&self) -> &'static str;

    /// The numbers that a record can give the model.
    fn keys(&self) -> &'static [ModelKey] {
        &[]
    }

    /// What one unit costs, in credits, while the market has [`Shelf::stock`] units. A trade
    /// of many units is asked about with the stock in the middle of the trade.
    fn price(&self, numbers: &[f32], shelf: &Shelf) -> f64;

    /// What a trader does next. Without an answer the trader stays for another while.
    fn next(&self, numbers: &[f32], trader: &Trader<'_>, rng: &mut SimRng) -> Option<Deal>;
}

/// The economies of an engine, by their names.
#[derive(Clone, Default)]
pub struct EconomyRegistry(BTreeMap<&'static str, Arc<dyn EconomyModel>>);

impl EconomyRegistry {
    pub fn get(&self, id: &str) -> Option<&Arc<dyn EconomyModel>> {
        self.0.get(id)
    }

    pub fn ids(&self) -> impl Iterator<Item = &'static str> {
        self.0.keys().copied()
    }
}

/// Adds economies to an engine.
pub trait EconomyEngine {
    fn economy_model(&mut self, model: impl EconomyModel + 'static) -> Result<(), EngineError>;
}

impl EconomyEngine for EngineBuilder {
    fn economy_model(&mut self, model: impl EconomyModel + 'static) -> Result<(), EngineError> {
        let id = model.id();
        let registry = self.registry::<EconomyRegistry>();
        if registry.0.contains_key(id) {
            return Err(EngineError::Twice {
                what: "economy model",
                id: id.to_string(),
            });
        }
        registry.0.insert(id, Arc::new(model));
        Ok(())
    }
}

/// An economy with the numbers of a record.
#[derive(Clone)]
pub struct EconomyDef {
    pub id: InternId,
    pub name: String,
    model: Arc<dyn EconomyModel>,
    /// In the order of the keys of the model.
    numbers: Box<[f32]>,
}

impl EconomyDef {
    pub(crate) fn read(
        id: InternId,
        name: &str,
        value: &Value,
        registry: &EconomyRegistry,
    ) -> Result<Self, FieldError> {
        let record = ModelRecord::read(value, "")?;
        let model = registry.get(&record.model).ok_or_else(|| {
            let ids: Vec<&str> = registry.ids().collect();
            let says = match ids.is_empty() {
                true => "This program has no economy".to_string(),
                false => format!("The economies are {}", listed(&ids)),
            };
            let says = format!("there is no economy `{}`. {says}", record.model);
            FieldError::new("model", says)
        })?;
        Ok(Self {
            id,
            name: name.to_string(),
            numbers: vehicle_api::numbers(&record, model.keys())?.into(),
            model: Arc::clone(model),
        })
    }

    pub fn price(&self, shelf: &Shelf) -> f64 {
        self.model.price(&self.numbers, shelf)
    }

    /// What `units` cost together when the market sells them, or what it pays for them
    /// when it buys them (`buys`). The price moves with every unit, and the one in the
    /// middle stands for all.
    pub fn total(&self, shelf: &Shelf, units: u32, buys: bool) -> i64 {
        let half = f64::from(units) / 2.0;
        let stock = shelf.stock + if buys { half } else { -half };
        let price = self.price(&Shelf { stock, ..*shelf });
        let total = (price * f64::from(units)).round();
        if total > 0.0 { total as i64 } else { 0 }
    }

    pub fn next(&self, trader: &Trader<'_>, rng: &mut SimRng) -> Option<Deal> {
        self.model.next(&self.numbers, trader, rng)
    }
}

impl fmt::Debug for EconomyDef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EconomyDef")
            .field("name", &self.name)
            .field("model", &self.model.id())
            .field("numbers", &self.numbers)
            .finish()
    }
}

impl PartialEq for EconomyDef {
    fn eq(&self, other: &Self) -> bool {
        (self.id, self.model.id(), &self.numbers) == (other.id, other.model.id(), &other.numbers)
    }
}
