//! Ships that fly between the places of a galaxy while no player is near.
//!
//! [`Traffic`] has the fleets and what the markets have in stock. A fleet costs nothing
//! while it waits or flies. Only when it leaves or arrives something happens, and the time
//! of that is known beforehand. How much a market has follows from the time too, because
//! places make goods and use them up evenly.
//!
//! A star system begins to live when a player comes into it for the first time. Before that
//! nothing of it is stored, because its fleets and its markets would be the same at every
//! later time.
//!
//! The random numbers of a fleet come from its record, its place in the list of the record
//! and the number of its steps. So it does not matter when a player looks at it.
//!
//! Groups that are enemies fight when they meet ([`fights`]).

mod fights;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use record_types::FieldError;
use sim_core::rng::mix64;
use sim_core::wire::{ByteReader, DecodeError, Writer};
use sim_core::{InternId, Medium, PartInstanceId, SimRng, UniverseId};
use sim_world::craft::RigidState;
use vehicle_api::skirmish::CombatProfile;
use vehicle_api::{PartRules, VehicleCatalog};

use crate::catalog::UniverseCatalog;
use crate::market::{Deal, MarketDef, Offer, Shelf, ShelfDef, Trader};
use crate::records::{TrafficRecord, TrafficWork};
use crate::trip::{self, HOUR_MS, Trip, Whereabouts};

pub use fights::{Fight, Fighter, Helper};

/// The most groups of ships that one record can have.
const MOST_FLEETS: u16 = 10_000;

/// The most ships that one group can have.
const MOST_SHIPS: u8 = 32;

/// The longest stay at a place, in seconds.
const LONGEST_STAY_S: f32 = 86_400.0;

/// The longest time until a new group comes, in seconds.
const LONGEST_AGAIN_S: f32 = 31_536_000.0;

/// The longest time that the repair of a ship takes, in hours.
const LONGEST_REPAIR_H: f32 = 10_000.0;

/// One unit of a good has so many parts. A market that makes one unit in an hour gets one
/// part in each millisecond, so nothing is ever rounded.
const PARTS: i64 = HOUR_MS as i64;

/// A step of a gap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Pace {
    /// Such a step needs more time than this to be left.
    left_ms: u64,
    /// How long the step is.
    step_ms: u64,
    /// A trader makes the trips of about this time at once, as one large deal.
    at_once_ms: u64,
}

/// After a gap, the time goes on in steps. The last hour goes exactly as it does in a game
/// that runs, the rest of the last day in steps of a minute, the rest of the last week in
/// steps of ten minutes, and everything before in steps of an hour.
const PACES: [Pace; 3] = [
    Pace {
        left_ms: 7 * 24 * HOUR_MS,
        step_ms: HOUR_MS,
        at_once_ms: 8 * HOUR_MS,
    },
    Pace {
        left_ms: 24 * HOUR_MS,
        step_ms: 600_000,
        at_once_ms: 2 * HOUR_MS,
    },
    Pace {
        left_ms: HOUR_MS,
        step_ms: 60_000,
        at_once_ms: HOUR_MS / 2,
    },
];

/// A trader who finds nothing to carry in a gap looks again after this part of the time that
/// is dealt with at once.
const LOOKS_IN_HAUL: u64 = 2;

/// Patrols and raiders fly on after this part of the time that is dealt with at once, because
/// they meet each other only when they come past.
const WATCHES_IN_GAP: u64 = 4;

/// In the steps of a gap, all trips that begin in so many hours are the same.
const GAP_HOURS: u64 = 240;

/// A fleet does at most so many things in one step of a gap.
const MOST_IN_STEP: usize = 2;

/// The planned trips are thrown away when there are more than this many.
const MOST_TRIPS: usize = 20_000;

/// A fleet of a whole ship has a hull of this many thousandths.
const WHOLE: u16 = 1_000;

/// A record of the kind `traffic` that was checked.
#[derive(Debug, Clone, PartialEq)]
pub struct TrafficDef {
    pub id: InternId,
    /// The id of the record as a text.
    pub name: String,
    pub record: TrafficRecord,
    /// The vehicle or the loadout.
    pub ship: InternId,
    /// The vehicle, also when `ship` is a loadout.
    pub vehicle: InternId,
    pub pilot: InternId,
    pub formation: InternId,
    /// The bodies and the stations between which the fleets fly.
    pub places: Vec<InternId>,
    /// How fast a new ship is in space, in metres per second.
    pub speed_m_s: f32,
    /// How many times as long as usual its jumps take. It cannot jump without a number.
    pub drive: Option<f32>,
    /// What a new ship can do in a fight. There is nothing for one that cannot be damaged.
    pub profile: Option<Arc<CombatProfile>>,
}

impl TrafficDef {
    pub(crate) fn read(
        id: InternId,
        name: &str,
        record: TrafficRecord,
    ) -> Result<Self, FieldError> {
        let wrong = |field: &str, says: String| Err(FieldError::new(field, says));
        if !(1..=MOST_FLEETS).contains(&record.fleets) {
            let says = format!("it is {} and must be 1 to {MOST_FLEETS}", record.fleets);
            return wrong("fleets", says);
        }
        if !(1..=MOST_SHIPS).contains(&record.count) {
            let says = format!("it is {} and must be 1 to {MOST_SHIPS}", record.count);
            return wrong("count", says);
        }
        if !(1.0..=LONGEST_STAY_S).contains(&record.stay_s) {
            let says = format!("it is {} and must be 1 to {LONGEST_STAY_S}", record.stay_s);
            return wrong("stay_s", says);
        }
        if !(0.0..=LONGEST_AGAIN_S).contains(&record.again_s) {
            let says = format!(
                "it is {} and must be 0 to {LONGEST_AGAIN_S}",
                record.again_s
            );
            return wrong("again_s", says);
        }
        if !(0.0..=1.0).contains(&record.meets) {
            let says = format!("it is {} and must be 0 to 1", record.meets);
            return wrong("meets", says);
        }
        if !(0.0..=LONGEST_REPAIR_H).contains(&record.repair_h) {
            let says = format!(
                "it is {} and must be 0 to {LONGEST_REPAIR_H}",
                record.repair_h
            );
            return wrong("repair_h", says);
        }
        if record.does != TrafficWork::Raid && record.places.len() < 2 {
            return wrong("places", "ships need two places to fly between them".into());
        }
        if record.places.is_empty() {
            return wrong(
                "places",
                "there is no place where the ships could be".into(),
            );
        }
        Ok(Self {
            id,
            name: name.to_string(),
            ship: InternId::of(&record.ship),
            vehicle: InternId::NONE,
            pilot: InternId::of(&record.pilot),
            formation: InternId::of(&record.formation),
            places: Vec::new(),
            speed_m_s: 0.0,
            drive: None,
            profile: None,
            record,
        })
    }

    /// Finds the numbers of the ship. The answer has the fields that are wrong.
    pub(crate) fn find_ship(&mut self, vehicles: &VehicleCatalog) -> Vec<FieldError> {
        let mut errors = Vec::new();
        let mut wrong = |field: &str, says: String| errors.push(FieldError::new(field, says));
        let record = &self.record;
        match vehicles.named(self.ship) {
            None => {
                let says = format!("there is no vehicle or loadout record `{}`", record.ship);
                wrong("ship", says);
            }
            Some((vehicle, parts)) => {
                let still = RigidState::default();
                let new = || PartInstanceId::default();
                let ship = vehicles.craft_with((vehicle, parts), still, Medium::Vacuum, new);
                self.vehicle = vehicle.id;
                self.speed_m_s = ship.stats.map_or(0.0, |stats| stats.top_speed);
                self.drive = (ship.systems.as_ref())
                    .and_then(|systems| vehicles.jump_time(systems, &PartRules::default()));
                self.profile =
                    (vehicles.profile(&ship, self.pilot, &PartRules::default())).map(Arc::new);
                if self.speed_m_s <= 0.0 {
                    wrong("ship", format!("`{}` cannot fly in space", record.ship));
                }
            }
        }
        if vehicles.pilot(self.pilot).is_none() {
            wrong(
                "pilot",
                format!("there is no pilot record `{}`", record.pilot),
            );
        }
        if vehicles.formation(self.formation).is_none() {
            let says = format!("there is no formation record `{}`", record.formation);
            wrong("formation", says);
        }
        errors
    }

    /// Whether the ships stay outside of a place that they have come to.
    pub fn waits_outside(&self) -> bool {
        self.record.does != TrafficWork::Trade
    }

    /// How many units of goods a fleet of `ships` ships carries at most.
    fn hold(&self, ships: usize) -> u32 {
        (self.record.hold).saturating_mul(u32::try_from(ships).unwrap_or(u32::MAX))
    }
}

/// A ship of a fleet that no cell has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FleetShip {
    /// How much of its hull is left, in thousandths.
    pub hull: u16,
}

/// Where a fleet is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stay {
    /// It is at a place until then, in the time of the galaxy.
    At { place: InternId, until_ms: u64 },
    /// It flies from one place to another and arrives then. All trips that began in the same
    /// hour of the galaxy are the same ([`Trip::plan`]).
    Way {
        from: InternId,
        to: InternId,
        hour: u64,
        until_ms: u64,
    },
}

impl Stay {
    /// When something happens to the fleet.
    pub fn until_ms(&self) -> u64 {
        match self {
            Self::At { until_ms, .. } | Self::Way { until_ms, .. } => *until_ms,
        }
    }

    fn encode(&self, out: &mut Writer) {
        match self {
            Self::At { place, until_ms } => {
                out.u8(0);
                place.encode(out);
                out.u64(*until_ms);
            }
            Self::Way {
                from,
                to,
                hour,
                until_ms,
            } => {
                out.u8(1);
                from.encode(out);
                to.encode(out);
                out.u64(*hour);
                out.u64(*until_ms);
            }
        }
    }

    fn decode(input: &mut ByteReader<'_>) -> Result<Self, DecodeError> {
        let at = input.at();
        Ok(match input.u8()? {
            0 => Self::At {
                place: InternId::decode(input)?,
                until_ms: input.u64()?,
            },
            1 => Self::Way {
                from: InternId::decode(input)?,
                to: InternId::decode(input)?,
                hour: input.u64()?,
                until_ms: input.u64()?,
            },
            _ => return Err(input.invalid("place of a fleet", at)),
        })
    }
}

/// A group of ships that flies on its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fleet {
    /// The record of the kind `traffic`.
    pub of: InternId,
    /// Its random numbers come from this.
    pub seed: u64,
    /// Without any ship, the group is lost, and a new one comes when its stay is over.
    pub ships: Vec<FleetShip>,
    pub stay: Stay,
    /// What it carries, and how many units.
    pub cargo: Option<(InternId, u32)>,
    pub credits: i64,
    /// How often it has left a place or arrived at one.
    pub steps: u32,
    /// Its ships are crafts of a cell now, and what happens to it is up to them.
    pub is_real: bool,
    /// Its ships stay outside of a place that they have come to.
    is_outside: bool,
    /// It has met an enemy already where it is about to arrive.
    has_met: bool,
    /// The number of the fight in which it takes part.
    fight: Option<UniverseId>,
    /// Until then it had enough to do with a fight in a gap, which has no number.
    busy_until_ms: u64,
}

impl Fleet {
    /// The place outside of which it waits for others.
    fn waits(&self) -> Option<InternId> {
        let is_free = !self.is_real && self.fight.is_none() && !self.ships.is_empty();
        match self.stay {
            Stay::At { place, .. } if self.is_outside && is_free => Some(place),
            _ => None,
        }
    }

    /// Its crews repair the ships for `ms` milliseconds.
    fn mend(&mut self, def: &TrafficDef, ms: f64) {
        let whole_ms = f64::from(def.record.repair_h) * HOUR_MS as f64;
        if whole_ms <= 0.0 {
            return;
        }
        let more = (ms / whole_ms).clamp(0.0, 1.0) * f64::from(WHOLE);
        for ship in &mut self.ships {
            ship.hull = ship.hull.saturating_add(more.round() as u16).min(WHOLE);
        }
    }

    fn dice(&self, seed: u64) -> SimRng {
        SimRng::new(seed ^ self.seed, u64::from(self.steps))
    }

    fn encode(&self, out: &mut Writer) {
        self.of.encode(out);
        out.u64(self.seed);
        out.u8(self.ships.len() as u8);
        for ship in &self.ships {
            out.u16(ship.hull);
        }
        self.stay.encode(out);
        let (good, units) = self.cargo.unwrap_or((InternId::NONE, 0));
        good.encode(out);
        out.u32(units);
        out.u64(self.credits as u64);
        out.u32(self.steps);
        for flag in [self.is_real, self.is_outside, self.has_met] {
            out.u8(u8::from(flag));
        }
        out.u64(self.fight.map_or(0, |fight| fight.0));
        out.u64(self.busy_until_ms);
    }

    fn decode(input: &mut ByteReader<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            of: InternId::decode(input)?,
            seed: input.u64()?,
            ships: (0..input.u8()?)
                .map(|_| Ok(FleetShip { hull: input.u16()? }))
                .collect::<Result<_, DecodeError>>()?,
            stay: Stay::decode(input)?,
            cargo: {
                let (good, units) = (InternId::decode(input)?, input.u32()?);
                (units > 0).then_some((good, units))
            },
            credits: input.u64()? as i64,
            steps: input.u32()?,
            is_real: input.u8()? != 0,
            is_outside: input.u8()? != 0,
            has_met: input.u8()? != 0,
            fight: Some(UniverseId(input.u64()?)).filter(|fight| fight.0 != 0),
            busy_until_ms: input.u64()?,
        })
    }
}

/// How much of a good a market had at one moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stock {
    /// In parts of a unit ([`PARTS`]).
    parts: i64,
    since_ms: u64,
}

impl Stock {
    fn new(def: &ShelfDef, since_ms: u64) -> Self {
        Self {
            parts: i64::from(def.stock) * PARTS,
            since_ms,
        }
    }

    /// The stock at `at_ms`, when nobody trades until then.
    fn at(self, def: &ShelfDef, at_ms: u64) -> Self {
        let gone = at_ms.saturating_sub(self.since_ms);
        let made = i128::from(def.per_hour) * i128::from(gone);
        let most = i128::from(def.most) * i128::from(PARTS);
        let parts = (i128::from(self.parts) + made).clamp(0, most);
        Self {
            parts: parts as i64,
            since_ms: self.since_ms.max(at_ms),
        }
    }

    fn shelf(self, def: &ShelfDef) -> Shelf {
        Shelf {
            good: def.good,
            price: def.price,
            stock: self.parts as f64 / PARTS as f64,
            most: f64::from(def.most),
        }
    }
}

/// Something that a fleet did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrafficEvent {
    pub fleet: UniverseId,
    pub at_ms: u64,
    pub what: TrafficStep,
}

/// What it did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrafficStep {
    Left {
        from: InternId,
        to: InternId,
    },
    Arrived(InternId),
    /// It bought or sold so many units for so many credits.
    Traded {
        at: InternId,
        good: InternId,
        units: u32,
        credits: i64,
        sold: bool,
    },
    /// It attacked this group.
    Attacked(UniverseId),
    /// It lost a ship. So many are left.
    Lost(u8),
    /// A ship that gave a fight up threw this much of a good away.
    Dropped {
        good: InternId,
        units: u32,
    },
    /// It took this much of a good from the group `from`.
    Took {
        from: UniverseId,
        good: InternId,
        units: u32,
    },
    /// A ship of the group has surrendered. It counts as lost.
    Surrendered,
    /// A new group came to this place after the old one was lost.
    Came(InternId),
}

/// The galaxy at one moment, as the traffic needs it.
#[derive(Clone, Copy)]
pub struct Skies<'a> {
    pub catalog: &'a Arc<UniverseCatalog>,
    pub vehicles: &'a VehicleCatalog,
    /// Whether the ships of one faction attack those of another one.
    pub at_war: &'a dyn Fn(u8, u8) -> bool,
    /// The seed of the universe.
    pub seed: u64,
}

/// The trips that were planned already. They follow from the catalogue, so a save does not
/// keep them, and two universes with different ones are the same.
#[derive(Debug, Clone, Default)]
struct Plans {
    of: Option<Arc<UniverseCatalog>>,
    trips: BTreeMap<(InternId, InternId, InternId, u64), Option<Arc<Trip>>>,
    /// The space around the places where the ships of a record wait, by the hour.
    ends: BTreeMap<(InternId, InternId, u64), Option<trip::End>>,
    /// What the goods of a market usually cost, with the hour for which that is. Only markets
    /// whose prices mods can change are here.
    prices: BTreeMap<InternId, (u64, Vec<u32>)>,
    fights: fights::Known,
}

impl PartialEq for Plans {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for Plans {}

impl Plans {
    /// Forgets everything that belongs to another catalogue.
    fn use_catalog(&mut self, catalog: &Arc<UniverseCatalog>) {
        if (self.of.as_ref()).is_some_and(|known| Arc::ptr_eq(known, catalog)) {
            return;
        }
        *self = Self {
            of: Some(Arc::clone(catalog)),
            ..Self::default()
        };
    }

    /// The good `shelf` of `market` with what it usually costs at `at_ms`.
    fn priced(
        &mut self,
        catalog: &Arc<UniverseCatalog>,
        market: &MarketDef,
        shelf: &ShelfDef,
        at_ms: u64,
    ) -> ShelfDef {
        let Some(economy) = (catalog.economy_at(market.at)).filter(|own| own.has_changes()) else {
            return *shelf;
        };
        self.use_catalog(catalog);
        let hour = at_ms / HOUR_MS;
        let known = self.prices.get(&market.id);
        if known.is_none_or(|(of, _)| *of != hour) {
            let prices = economy.usual_prices(catalog, market, hour);
            self.prices.insert(market.id, (hour, prices));
        }
        let nth = (market.shelves).binary_search_by_key(&shelf.good, |shelf| shelf.good);
        let prices = self.prices.get(&market.id).map(|(_, prices)| prices);
        let price = nth.ok().and_then(|nth| prices?.get(nth).copied());
        ShelfDef {
            price: price.unwrap_or(shelf.price),
            ..*shelf
        }
    }

    /// Where the fleet `seed` of the record `def` waits close to `place`.
    fn waiting(
        &mut self,
        catalog: &Arc<UniverseCatalog>,
        def: &TrafficDef,
        place: InternId,
        (galaxy_ms, seed): (u64, u64),
    ) -> Option<[f64; 3]> {
        self.use_catalog(catalog);
        if self.ends.len() > MOST_TRIPS {
            self.ends.clear();
        }
        let hour = galaxy_ms / HOUR_MS;
        let end = (self.ends.entry((def.id, place, hour)))
            .or_insert_with(|| trip::end_at(catalog, def, place, hour * HOUR_MS));
        trip::waiting(catalog, (place, (*end)?), galaxy_ms, seed)
    }

    fn trip(
        &mut self,
        catalog: &Arc<UniverseCatalog>,
        def: &TrafficDef,
        (from, to): (InternId, InternId),
        hour: u64,
    ) -> Option<Arc<Trip>> {
        self.use_catalog(catalog);
        if self.trips.len() > MOST_TRIPS {
            self.trips.clear();
        }
        let key = (def.id, from, to, hour);
        (self.trips.entry(key))
            .or_insert_with(|| Trip::plan(catalog, def, (from, to), hour).map(Arc::new))
            .clone()
    }
}

/// All fleets and markets that live.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Traffic {
    /// The time of the galaxy that all of it has come to.
    now_ms: u64,
    /// The star systems in which a player was.
    systems: BTreeSet<InternId>,
    /// The records whose fleets fly.
    begun: BTreeSet<InternId>,
    /// What the markets have, by the market and the good. A market that nobody has traded
    /// with has only what its record says.
    stocks: BTreeMap<(InternId, InternId), Stock>,
    fleets: BTreeMap<UniverseId, Fleet>,
    /// By the number of the group that attacks.
    fights: BTreeMap<UniverseId, Fight>,
    /// When something happens to each fleet, or when the fight that it began ends. It follows
    /// from the fleets and the fights.
    due: BTreeSet<(u64, UniverseId)>,
    /// The groups that wait outside of each place. It follows from the fleets.
    outside: BTreeMap<InternId, BTreeSet<UniverseId>>,
    /// A number that is another one whenever a fleet or a market is different. It follows
    /// from them too.
    print: u64,
    plans: Plans,
}

/// A number that stands for `bytes`.
fn print_of(bytes: &[u8]) -> u64 {
    (bytes.chunks(8)).fold(bytes.len() as u64, |print, part| {
        let mut word = [0; 8];
        word[..part.len()].copy_from_slice(part);
        mix64(print ^ u64::from_le_bytes(word))
    })
}

fn print_fleet(id: UniverseId, fleet: &Fleet) -> u64 {
    let mut out = Writer::default();
    out.u64(id.0);
    fleet.encode(&mut out);
    print_of(&out.0)
}

fn print_stock((market, good): (InternId, InternId), stock: &Stock) -> u64 {
    let parts = [market.0, good.0, stock.parts as u64, stock.since_ms];
    (parts.into_iter()).fold(parts.len() as u64, |print, part| mix64(print ^ part))
}

impl Traffic {
    /// Whether anything lives.
    pub fn is_empty(&self) -> bool {
        self.systems.is_empty() && self.begun.is_empty()
    }

    pub fn now_ms(&self) -> u64 {
        self.now_ms
    }

    /// A number that stands for all of it. It costs nothing, however many fleets there are.
    pub fn print(&self) -> u64 {
        let begun = (self.systems.iter().chain(&self.begun)).fold(0, |sum, id| sum ^ mix64(id.0));
        self.print ^ begun ^ mix64(self.now_ms)
    }

    /// By rising number.
    pub fn fleets(&self) -> impl Iterator<Item = (UniverseId, &Fleet)> {
        self.fleets.iter().map(|(id, fleet)| (*id, fleet))
    }

    pub fn fleet(&self, id: UniverseId) -> Option<&Fleet> {
        self.fleets.get(&id)
    }

    /// The star systems that live.
    pub fn systems(&self) -> &BTreeSet<InternId> {
        &self.systems
    }

    /// What the market at `place` has now.
    pub fn shelves(&self, catalog: &UniverseCatalog, place: InternId) -> Vec<Shelf> {
        let shop = catalog.market_at(place).zip(catalog.economy_at(place));
        let Some((market, economy)) = shop else {
            return Vec::new();
        };
        let prices = economy.usual_prices(catalog, market, self.now_ms / HOUR_MS);
        (market.shelves.iter().zip(prices))
            .map(|(def, price)| {
                let def = ShelfDef { price, ..*def };
                self.stock(market, &def, self.now_ms).shelf(&def)
            })
            .collect()
    }

    fn stocked(
        &mut self,
        catalog: &Arc<UniverseCatalog>,
        market: &MarketDef,
        at_ms: u64,
    ) -> Vec<Shelf> {
        (market.shelves.iter())
            .map(|def| {
                let def = self.plans.priced(catalog, market, def, at_ms);
                self.stock(market, &def, at_ms).shelf(&def)
            })
            .collect()
    }

    fn stock(&self, market: &MarketDef, def: &ShelfDef, at_ms: u64) -> Stock {
        (self.stocks.get(&(market.id, def.good)))
            .map_or_else(|| Stock::new(def, at_ms), |stock| stock.at(def, at_ms))
    }

    /// Changes the stock of a market by `units`.
    fn put(&mut self, market: &MarketDef, def: &ShelfDef, at_ms: u64, units: i64) {
        let mut stock = self.stock(market, def, at_ms);
        stock.parts += units * PARTS;
        self.put_stock((market.id, def.good), stock);
    }

    fn put_stock(&mut self, key: (InternId, InternId), stock: Stock) {
        self.print ^= print_stock(key, &stock);
        if let Some(old) = self.stocks.insert(key, stock) {
            self.print ^= print_stock(key, &old);
        }
    }

    /// The fleets that fly from the start of a game on begin. `new_id` gives each fleet its
    /// permanent number.
    pub fn begin(
        &mut self,
        skies: Skies<'_>,
        now_ms: u64,
        new_id: &mut dyn FnMut() -> Option<UniverseId>,
    ) {
        self.now_ms = self.now_ms.max(now_ms);
        let all: Vec<InternId> = (skies.catalog.traffic())
            .filter(|def| def.record.always)
            .map(|def| def.id)
            .collect();
        for def in all {
            self.start(skies, def, new_id);
        }
    }

    /// A player has come into `system`. When it is the first time, its markets and the
    /// fleets that fly there begin to live.
    pub fn touch(
        &mut self,
        skies: Skies<'_>,
        system: InternId,
        now_ms: u64,
        new_id: &mut dyn FnMut() -> Option<UniverseId>,
    ) {
        if !self.systems.insert(system) {
            return;
        }
        self.now_ms = self.now_ms.max(now_ms);
        let catalog = skies.catalog;
        let is_here = |place: InternId| catalog.place(place).is_some_and(|at| at.system == system);
        for market in catalog.markets().filter(|market| is_here(market.at)) {
            for def in &market.shelves {
                let key = (market.id, def.good);
                if !self.stocks.contains_key(&key) {
                    self.put_stock(key, Stock::new(def, now_ms));
                }
            }
        }
        let all: Vec<InternId> = (catalog.traffic())
            .filter(|def| def.places.iter().any(|place| is_here(*place)))
            .map(|def| def.id)
            .collect();
        for def in all {
            self.start(skies, def, new_id);
        }
    }

    /// The fleets of a record begin to fly. Half of them are on their way already.
    fn start(
        &mut self,
        skies: Skies<'_>,
        def: InternId,
        new_id: &mut dyn FnMut() -> Option<UniverseId>,
    ) {
        let Some(def) = skies.catalog.traffic_of(def) else {
            return;
        };
        if !self.begun.insert(def.id) {
            return;
        }
        for nth in 0..def.record.fleets {
            let Some(id) = new_id() else { return };
            let seed = mix64(mix64(def.id.0) ^ u64::from(nth));
            let mut fleet = Fleet {
                of: def.id,
                seed,
                ships: new_ships(def),
                stay: Stay::At {
                    place: InternId::NONE,
                    until_ms: 0,
                },
                cargo: None,
                credits: i64::from(def.record.credits),
                steps: 0,
                is_real: false,
                is_outside: def.waits_outside(),
                has_met: false,
                fight: None,
                busy_until_ms: 0,
            };
            let mut dice = fleet.dice(skies.seed);
            let pick = |dice: &mut SimRng| def.places[dice.below(def.places.len() as u32) as usize];
            let place = pick(&mut dice);
            let goal = pick(&mut dice);
            let hour = self.now_ms / HOUR_MS;
            let trip = (dice.below(2) == 0)
                .then(|| self.plans.trip(skies.catalog, def, (place, goal), hour))
                .flatten();
            fleet.stay = match trip {
                Some(trip) => {
                    let left = trip.whole_ms() as f64 * f64::from(dice.unit());
                    fleet.cargo = first_cargo(skies.catalog, def, (place, goal), &fleet);
                    Stay::Way {
                        from: place,
                        to: goal,
                        hour,
                        until_ms: self.now_ms + left as u64 + 1,
                    }
                }
                None => {
                    let left = stay_ms(def) * f64::from(dice.unit());
                    Stay::At {
                        place,
                        until_ms: self.now_ms + left as u64 + 1,
                    }
                }
            };
            fleet.steps = 1;
            self.insert(id, fleet);
        }
    }

    fn insert(&mut self, id: UniverseId, fleet: Fleet) {
        if !fleet.is_real && fleet.fight.is_none() {
            self.due.insert((fleet.stay.until_ms(), id));
        }
        if let Some(place) = fleet.waits() {
            self.outside.entry(place).or_default().insert(id);
        }
        self.print ^= print_fleet(id, &fleet);
        self.fleets.insert(id, fleet);
    }

    /// Changes a fleet. Nothing happens when there is none with this number.
    pub fn change(&mut self, id: UniverseId, change: impl FnOnce(&mut Fleet)) {
        if let Some(mut fleet) = self.take(id) {
            change(&mut fleet);
            self.insert(id, fleet);
        }
    }

    /// Takes a fleet out for good.
    pub fn take(&mut self, id: UniverseId) -> Option<Fleet> {
        let fleet = self.fleets.remove(&id)?;
        if fleet.fight.is_none() {
            self.due.remove(&(fleet.stay.until_ms(), id));
        }
        if let Some(place) = fleet.waits()
            && let Some(waiting) = self.outside.get_mut(&place)
        {
            waiting.remove(&id);
            if waiting.is_empty() {
                self.outside.remove(&place);
            }
        }
        self.print ^= print_fleet(id, &fleet);
        Some(fleet)
    }

    /// The ship with the place `nth` in a fleet is gone for good, and its part of the cargo
    /// too. When it was the last one, another group comes later, if the record says so.
    pub fn lose(&mut self, skies: Skies<'_>, id: UniverseId, nth: usize) -> Option<TrafficEvent> {
        self.lose_at(skies, id, nth, self.now_ms)
    }

    fn lose_at(
        &mut self,
        skies: Skies<'_>,
        id: UniverseId,
        nth: usize,
        at_ms: u64,
    ) -> Option<TrafficEvent> {
        let count = self.fleets.get(&id).map(|fleet| fleet.ships.len());
        let count = count.filter(|count| nth < *count)?;
        let mut fleet = self.take(id)?;
        let count = count as u32;
        fleet.ships.remove(nth);
        fleet.cargo = fleet
            .cargo
            .map(|(good, units)| (good, units - units.div_ceil(count)))
            .filter(|(_, units)| *units > 0);
        let left = fleet.ships.len() as u8;
        if left == 0 {
            let def = skies.catalog.traffic_of(fleet.of);
            let mut dice = fleet.dice(skies.seed);
            fleet.steps = fleet.steps.wrapping_add(1);
            fleet.is_real = false;
            fleet.has_met = false;
            fleet.cargo = None;
            if let Some(def) = def.filter(|def| def.record.again_s > 0.0) {
                fleet.credits = i64::from(def.record.credits);
                let after = f64::from(def.record.again_s) * 1_000.0;
                fleet.stay = Stay::At {
                    place: def.places[dice.below(def.places.len() as u32) as usize],
                    until_ms: at_ms + after as u64,
                };
                self.insert(id, fleet);
            }
        } else {
            self.insert(id, fleet);
        }
        Some(TrafficEvent {
            fleet: id,
            at_ms,
            what: TrafficStep::Lost(left),
        })
    }

    /// The ship with the place `nth` in a fleet throws its part of the cargo away. The answer is
    /// what it was.
    pub fn drop_cargo(&mut self, id: UniverseId, nth: usize) -> Option<(InternId, u32)> {
        let mut fleet = self.take(id)?;
        let count = u32::try_from(fleet.ships.len()).ok()?;
        let part = (fleet.cargo.filter(|_| nth < fleet.ships.len()))
            .map(|(good, units)| (good, units.div_ceil(count.max(1))));
        if let (Some((good, part)), Some((_, units))) = (part, fleet.cargo) {
            fleet.cargo = (units > part).then_some((good, units - part));
        }
        self.insert(id, fleet);
        part
    }

    /// A fleet takes goods that somebody else threw away, as far as it has room for them and
    /// nothing else on board. The answer is how many units it took.
    pub fn take_cargo(
        &mut self,
        skies: Skies<'_>,
        id: UniverseId,
        (good, units): (InternId, u32),
    ) -> u32 {
        let Some(fleet) = self.fleets.get(&id) else {
            return 0;
        };
        let hold =
            (skies.catalog.traffic_of(fleet.of)).map_or(0, |def| def.hold(fleet.ships.len()));
        let has = match fleet.cargo {
            Some((own, _)) if own != good => return 0,
            cargo => cargo.map_or(0, |(_, units)| units),
        };
        let took = units.min(hold.saturating_sub(has));
        if took > 0 {
            self.change(id, |fleet| fleet.cargo = Some((good, has + took)));
        }
        took
    }

    /// A fleet whose ships are real leaves the place where it is, or it has arrived. The time
    /// of its stay does not matter.
    pub fn go_on(&mut self, skies: Skies<'_>, id: UniverseId) -> Vec<TrafficEvent> {
        let mut told = Vec::new();
        self.act(skies, id, (self.now_ms, 0), &mut told);
        told
    }

    /// Puts the time on to `to_ms`. After a gap, the steps are longer the longer ago it is
    /// ([`PACES`]). The answer is what the fleets did, in the order in which they did it. Of the
    /// time more than an hour ago, it has only the groups that are lost or new.
    pub fn catch_up_to(&mut self, skies: Skies<'_>, to_ms: u64) -> Vec<TrafficEvent> {
        let mut told = Vec::new();
        if self.due.is_empty() {
            self.now_ms = self.now_ms.max(to_ms);
        }
        while self.now_ms < to_ms {
            let left = to_ms - self.now_ms;
            match PACES.iter().find(|pace| left > pace.left_ms) {
                Some(pace) => self.step(skies, *pace, &mut told),
                None => self.run(skies, to_ms, &mut told),
            }
        }
        told
    }

    /// Whether something happens until `to_ms`.
    pub fn is_due(&self, to_ms: u64) -> bool {
        self.due.first().is_some_and(|(at_ms, _)| *at_ms <= to_ms)
    }

    /// The time goes on to `to_ms`, and nothing happens until then.
    pub fn wait_until(&mut self, to_ms: u64) {
        self.now_ms = self.now_ms.max(to_ms);
    }

    /// Everything until `to_ms` happens exactly when it does.
    fn run(&mut self, skies: Skies<'_>, to_ms: u64, told: &mut Vec<TrafficEvent>) {
        while let Some((at_ms, id)) = self.due.first().copied().filter(|(at, _)| *at <= to_ms) {
            self.act(skies, id, (at_ms, 0), told);
        }
        self.now_ms = to_ms;
    }

    /// A long step. No fleet does more than a few things in it, and what would come too
    /// early waits for its end.
    fn step(&mut self, skies: Skies<'_>, pace: Pace, told: &mut Vec<TrafficEvent>) {
        let to_ms = self.now_ms + pace.step_ms;
        let mut all = Vec::new();
        for _ in 0..MOST_IN_STEP {
            let due: Vec<(u64, UniverseId)> = (self.due.iter())
                .take_while(|(at, _)| *at <= to_ms)
                .copied()
                .collect();
            for (at_ms, id) in due {
                self.act(skies, id, (at_ms, pace.at_once_ms), &mut all);
            }
        }
        let lasts = |what| {
            let trade = matches!(
                what,
                TrafficStep::Left { .. } | TrafficStep::Arrived(_) | TrafficStep::Traded { .. }
            );
            !trade
        };
        told.extend(all.into_iter().filter(|event| lasts(event.what)));
        let late: Vec<UniverseId> = (self.due.iter())
            .take_while(|(at, _)| *at <= to_ms)
            .map(|(_, id)| *id)
            .collect();
        for id in late {
            self.change(id, |fleet| match &mut fleet.stay {
                Stay::At { until_ms, .. } | Stay::Way { until_ms, .. } => *until_ms = to_ms + 1,
            });
        }
        self.now_ms = to_ms;
    }

    /// The fleet `id` arrives or leaves. In a gap, a fleet that leaves does everything of the
    /// next `at_once_ms` at once.
    fn act(
        &mut self,
        skies: Skies<'_>,
        id: UniverseId,
        (mut at_ms, at_once_ms): (u64, u64),
        told: &mut Vec<TrafficEvent>,
    ) {
        if self.fights.contains_key(&id) {
            self.end_fight(skies, id, at_ms, told);
            return;
        }
        let is_gap = at_once_ms > 0;
        let arrives = (self.fleets.get(&id)).and_then(|fleet| match fleet.stay {
            Stay::Way { to, .. } if !fleet.has_met => Some(to),
            _ => None,
        });
        if let Some(to) = arrives
            && self.pass(skies, id, (to, 1), (at_ms, is_gap), told)
        {
            if !is_gap {
                // It arrives after the fight.
                self.change(id, |fleet| fleet.has_met = true);
                return;
            }
            let Some(fleet) = (self.fleets.get(&id)).filter(|fleet| !fleet.ships.is_empty()) else {
                return;
            };
            at_ms = at_ms.max(fleet.busy_until_ms);
        }
        let Some(mut fleet) = self.take(id) else {
            return;
        };
        let Some(def) = skies.catalog.traffic_of(fleet.of) else {
            // The game goes on with other records.
            return;
        };
        let mut dice = fleet.dice(skies.seed);
        fleet.steps = fleet.steps.wrapping_add(1);
        fleet.has_met = false;
        // Where it comes past others that wait, and how often.
        let mut passes = Vec::new();
        let mut tell = |what| {
            told.push(TrafficEvent {
                fleet: id,
                at_ms,
                what,
            });
        };
        // A group that lost some of its ships gets others while it is at a place.
        let again_ms = f64::from(def.record.again_s) * 1_000.0;
        let is_short = !fleet.is_real && fleet.ships.len() < usize::from(def.record.count);
        let is_docked = matches!(fleet.stay, Stay::At { .. }) && !fleet.ships.is_empty();
        if is_short && is_docked && again_ms > 0.0 {
            let was_there_ms = stay_ms(def).max((at_once_ms / WATCHES_IN_GAP) as f64);
            if f64::from(dice.unit()) < was_there_ms / again_ms {
                fleet.ships.push(FleetShip { hull: WHOLE });
            }
        }
        match fleet.stay {
            Stay::At { place, .. } if fleet.ships.is_empty() => {
                fleet.ships = new_ships(def);
                tell(TrafficStep::Came(place));
                fleet.stay = Stay::At {
                    place,
                    until_ms: at_ms + stay_ms(def) as u64,
                };
            }
            Stay::Way { from, to, hour, .. } => {
                tell(TrafficStep::Arrived(to));
                let trip = self.plans.trip(skies.catalog, def, (from, to), hour);
                fleet.mend(def, trip.map_or(0.0, |trip| trip.whole_ms() as f64));
                if let Some(sold) = self.sell(skies.catalog, &mut fleet, to, at_ms) {
                    tell(sold);
                }
                let stay = stay_ms(def) * f64::from(0.5 + dice.unit());
                fleet.stay = Stay::At {
                    place: to,
                    until_ms: at_ms + stay as u64,
                };
            }
            Stay::At { place, .. } if at_once_ms > 0 && fleet.cargo.is_none() => {
                let when = (at_ms, at_once_ms);
                // The crews worked while the ships were where they are now.
                let watch_ms = (at_once_ms / WATCHES_IN_GAP) as f64;
                fleet.mend(def, watch_ms.max(stay_ms(def)));
                (fleet.stay, passes) =
                    self.haul(skies.catalog, (def, &mut fleet), place, when, &mut dice);
            }
            Stay::At { place, .. } => {
                let hour = at_ms / HOUR_MS;
                fleet.mend(def, stay_ms(def));
                let goal = match def.record.does {
                    TrafficWork::Trade => self
                        .trade(skies.catalog, (def, &mut fleet), place, at_ms, &mut dice)
                        .map(|(goal, bought)| {
                            bought.into_iter().for_each(&mut tell);
                            goal
                        }),
                    TrafficWork::Patrol | TrafficWork::Raid => {
                        Some(def.places[dice.below(def.places.len() as u32) as usize])
                    }
                };
                let trip = goal.and_then(|goal| {
                    let trip = self.plans.trip(skies.catalog, def, (place, goal), hour)?;
                    Some((goal, trip))
                });
                fleet.stay = match trip {
                    Some((goal, trip)) => {
                        tell(TrafficStep::Left {
                            from: place,
                            to: goal,
                        });
                        passes.push((place, 1));
                        Stay::Way {
                            from: place,
                            to: goal,
                            hour,
                            until_ms: at_ms + trip.whole_ms(),
                        }
                    }
                    None => Stay::At {
                        place,
                        until_ms: at_ms + stay_ms(def) as u64,
                    },
                };
            }
        }
        self.insert(id, fleet);
        for pass in passes {
            if self.pass(skies, id, pass, (at_ms, is_gap), told) {
                break;
            }
        }
    }

    /// The fleet sells what it carries, as far as the market at `place` has room for it.
    fn sell(
        &mut self,
        catalog: &Arc<UniverseCatalog>,
        fleet: &mut Fleet,
        place: InternId,
        at_ms: u64,
    ) -> Option<TrafficStep> {
        let (good, carried) = fleet.cargo?;
        let market = catalog.market_at(place)?;
        let (def, economy) = (market.shelf(good)?, catalog.economy_at(place)?);
        let def = &self.plans.priced(catalog, market, def, at_ms);
        let stock = self.stock(market, def, at_ms);
        let room = (i64::from(def.most) * PARTS - stock.parts) / PARTS;
        let units = u32::try_from(room).unwrap_or(0).min(carried);
        if units == 0 {
            return None;
        }
        let credits = economy.total(&stock.shelf(def), units, true);
        self.put(market, def, at_ms, i64::from(units));
        fleet.credits = fleet.credits.saturating_add(credits);
        fleet.cargo = (carried > units).then_some((good, carried - units));
        Some(TrafficStep::Traded {
            at: place,
            good,
            units,
            credits,
            sold: true,
        })
    }

    /// The fleet buys something at `place`. The answer is where it goes with that, and what it
    /// bought.
    fn trade(
        &mut self,
        catalog: &Arc<UniverseCatalog>,
        (def, fleet): (&TrafficDef, &mut Fleet),
        place: InternId,
        at_ms: u64,
        dice: &mut SimRng,
    ) -> Option<(InternId, Option<TrafficStep>)> {
        let hour = at_ms / HOUR_MS;
        let deal = self.choose(catalog, (def, fleet), place, (at_ms, hour), dice)?;
        let bought = (deal.buys.filter(|_| fleet.cargo.is_none())).and_then(|(good, units)| {
            let (economy, market) = (catalog.economy_at(place)?, catalog.market_at(place)?);
            let own = &(self.plans).priced(catalog, market, market.shelf(good)?, at_ms);
            let stock = self.stock(market, own, at_ms);
            let there = u32::try_from(stock.parts / PARTS).unwrap_or(0);
            let units = units.min(there).min(def.hold(fleet.ships.len()));
            let credits = economy.total(&stock.shelf(own), units, false);
            if units == 0 || credits > fleet.credits {
                return None;
            }
            self.put(market, own, at_ms, -i64::from(units));
            fleet.credits -= credits;
            fleet.cargo = Some((good, units));
            Some(TrafficStep::Traded {
                at: place,
                good,
                units,
                credits,
                sold: false,
            })
        });
        Some((deal.to, bought))
    }

    /// What the economy at `place` lets a fleet do next there.
    fn choose(
        &mut self,
        catalog: &Arc<UniverseCatalog>,
        (def, fleet): (&TrafficDef, &Fleet),
        place: InternId,
        (at_ms, hour): (u64, u64),
        dice: &mut SimRng,
    ) -> Option<Deal> {
        let economy = catalog.economy_at(place)?;
        let market = catalog.market_at(place);
        let here = market.map_or_else(Vec::new, |market| self.stocked(catalog, market, at_ms));
        let mut others = Vec::new();
        for at in def.places.iter().filter(|at| **at != place) {
            let trip = self.plans.trip(catalog, def, (place, *at), hour);
            if let (Some(trip), Some(market)) = (trip, catalog.market_at(*at)) {
                others.push(Offer {
                    at: *at,
                    way_s: trip.whole_ms() as f64 / 1_000.0,
                    shelves: self.stocked(catalog, market, at_ms),
                });
            }
        }
        economy.next(
            &Trader {
                work: def.id,
                at: place,
                galaxy_ms: at_ms,
                here: &here,
                others: &others,
                hold: def.hold(fleet.ships.len()),
                credits: fleet.credits,
                cargo: fleet.cargo,
                stay_s: f64::from(def.record.stay_s),
            },
            dice,
        )
    }

    /// What an empty fleet at `place` does in about `at_once_ms` of a gap. A trader picks one
    /// way and one good, flies to and fro all the time, and is at the other end afterwards. The
    /// answer has also the places that it comes past, each with how often.
    fn haul(
        &mut self,
        catalog: &Arc<UniverseCatalog>,
        (def, fleet): (&TrafficDef, &mut Fleet),
        place: InternId,
        (at_ms, at_once_ms): (u64, u64),
        dice: &mut SimRng,
    ) -> (Stay, Vec<(InternId, u32)>) {
        let stays = |place: InternId, ms: u64| Stay::At {
            place,
            until_ms: at_ms + ms,
        };
        let stay = stay_ms(def) as u64;
        let hour = at_ms / HOUR_MS / GAP_HOURS * GAP_HOURS;
        if def.record.does != TrafficWork::Trade {
            let goal = def.places[dice.below(def.places.len() as u32) as usize];
            let trip = self.plans.trip(catalog, def, (place, goal), hour);
            let each_ms = (stay + trip.map_or(0, |trip| trip.whole_ms())).max(1);
            let lasts_ms = each_ms.max(at_once_ms / WATCHES_IN_GAP);
            let passes = u32::try_from(lasts_ms / each_ms).unwrap_or(u32::MAX);
            return (stays(goal, lasts_ms), vec![(place, passes), (goal, passes)]);
        }
        let deal = self.choose(catalog, (def, fleet), place, (at_ms, hour), dice);
        let trip = deal.and_then(|deal| {
            let trip = self.plans.trip(catalog, def, (place, deal.to), hour)?;
            Some((deal, trip.whole_ms()))
        });
        let Some((deal, way_ms)) = trip else {
            return (stays(place, stay), Vec::new());
        };
        let round_ms = 2 * (way_ms + stay);
        let rounds = (at_once_ms / round_ms).max(1);
        let has_sold = (deal.buys).is_some_and(|bought| {
            self.carry(catalog, fleet, (place, deal.to), bought, (at_ms, rounds))
        });
        let (lasts_ms, passes) = match has_sold {
            true => (
                rounds * round_ms,
                u32::try_from(2 * rounds).unwrap_or(u32::MAX),
            ),
            // Whoever finds nothing to carry does not look everywhere in a gap.
            false => ((way_ms + stay).max(at_once_ms / LOOKS_IN_HAUL), 1),
        };
        let ends = vec![(place, passes), (deal.to, passes)];
        (stays(deal.to, lasts_ms), ends)
    }

    /// A fleet carries `units` of a good from one market to another, and `rounds` times as many
    /// when they are there and the other market has room for them.
    fn carry(
        &mut self,
        catalog: &Arc<UniverseCatalog>,
        fleet: &mut Fleet,
        (from, to): (InternId, InternId),
        (good, units): (InternId, u32),
        (at_ms, rounds): (u64, u64),
    ) -> bool {
        let shop = |at: InternId| {
            let market = catalog.market_at(at)?;
            Some((market, market.shelf(good)?, catalog.economy_at(at)?))
        };
        let (Some((source, own, buys)), Some((goal, other, sells))) = (shop(from), shop(to)) else {
            return false;
        };
        let own = &self.plans.priced(catalog, source, own, at_ms);
        let other = &self.plans.priced(catalog, goal, other, at_ms);
        let (stock, wanted) = (
            self.stock(source, own, at_ms),
            self.stock(goal, other, at_ms),
        );
        let room = i64::from(other.most) - wanted.parts.div_euclid(PARTS) - 1;
        let units = (u64::from(units) * rounds)
            .min(u64::try_from(stock.parts / PARTS).unwrap_or(0))
            .min(u64::try_from(room).unwrap_or(0));
        let units = u32::try_from(units).unwrap_or(u32::MAX);
        let costs = buys.total(&stock.shelf(own), units, false);
        // The credits of each round pay for the next one.
        if units == 0 || costs / rounds as i64 > fleet.credits {
            return false;
        }
        let pays = sells.total(&wanted.shelf(other), units, true);
        self.put(source, own, at_ms, -i64::from(units));
        self.put(goal, other, at_ms, i64::from(units));
        fleet.credits = fleet.credits.saturating_add(pays - costs);
        true
    }

    /// The trip that a fleet is on.
    pub fn trip(&mut self, skies: Skies<'_>, id: UniverseId) -> Option<Arc<Trip>> {
        let fleet = self.fleets.get(&id)?;
        let Stay::Way { from, to, hour, .. } = fleet.stay else {
            return None;
        };
        let def = skies.catalog.traffic_of(fleet.of)?;
        self.plans.trip(skies.catalog, def, (from, to), hour)
    }

    /// Where the ships of the fleet `id` wait close to `place`, in metres from its middle.
    fn waiting(
        &mut self,
        catalog: &Arc<UniverseCatalog>,
        id: UniverseId,
        place: InternId,
        galaxy_ms: u64,
    ) -> Option<[f64; 3]> {
        let fleet = self.fleets.get(&id)?;
        let def = catalog.traffic_of(fleet.of)?;
        (self.plans).waiting(catalog, def, place, (galaxy_ms, fleet.seed))
    }

    /// Where the ships of a fleet are at `galaxy_ms`. Traders at a place are inside of it, and
    /// so they are nowhere. Other ships wait outside.
    pub fn place(
        &mut self,
        skies: Skies<'_>,
        id: UniverseId,
        galaxy_ms: u64,
    ) -> Option<Whereabouts> {
        if let Some((_, fight)) = self.fight_of(id) {
            return Some(Whereabouts::Near {
                place: fight.place,
                from_m: fight.at_mm.map(|part| part as f64 / 1_000.0),
                vel: [0.0; 3],
                is_leaving: false,
            });
        }
        if let Some(place) = self.waits_at(skies, id) {
            return Some(Whereabouts::Near {
                place,
                from_m: self.waiting(skies.catalog, id, place, galaxy_ms)?,
                vel: [0.0; 3],
                is_leaving: false,
            });
        }
        let trip = self.trip(skies, id)?;
        let fleet = self.fleets.get(&id)?;
        let left = fleet.stay.until_ms().saturating_sub(galaxy_ms);
        let gone = trip.whole_ms().saturating_sub(left);
        trip.at(skies.catalog, gone, galaxy_ms, fleet.seed)
    }

    /// The place outside of which the ships of a fleet wait.
    pub fn waits_at(&self, skies: Skies<'_>, id: UniverseId) -> Option<InternId> {
        let fleet = self.fleets.get(&id)?;
        let work = skies.catalog.traffic_of(fleet.of)?.record.does;
        match fleet.stay {
            Stay::At { place, .. } if work != TrafficWork::Trade && !fleet.ships.is_empty() => {
                Some(place)
            }
            _ => None,
        }
    }

    pub fn encode(&self, out: &mut Writer) {
        out.u64(self.now_ms);
        for list in [&self.systems, &self.begun] {
            out.u32(list.len() as u32);
            for id in list {
                id.encode(out);
            }
        }
        out.u32(self.stocks.len() as u32);
        for ((market, good), stock) in &self.stocks {
            market.encode(out);
            good.encode(out);
            out.u64(stock.parts as u64);
            out.u64(stock.since_ms);
        }
        out.u32(self.fleets.len() as u32);
        for (id, fleet) in &self.fleets {
            out.u64(id.0);
            fleet.encode(out);
        }
        self.encode_fights(out);
    }

    pub fn decode(input: &mut ByteReader<'_>) -> Result<Self, DecodeError> {
        let mut read = Self {
            now_ms: input.u64()?,
            ..Self::default()
        };
        for list in [&mut read.systems, &mut read.begun] {
            for _ in 0..input.u32()? {
                list.insert(InternId::decode(input)?);
            }
        }
        for _ in 0..input.u32()? {
            let key = (InternId::decode(input)?, InternId::decode(input)?);
            let stock = Stock {
                parts: input.u64()? as i64,
                since_ms: input.u64()?,
            };
            read.put_stock(key, stock);
        }
        for _ in 0..input.u32()? {
            let id = UniverseId(input.u64()?);
            let fleet = Fleet::decode(input)?;
            read.insert(id, fleet);
        }
        read.decode_fights(input)?;
        Ok(read)
    }
}

fn new_ships(def: &TrafficDef) -> Vec<FleetShip> {
    vec![FleetShip { hull: WHOLE }; usize::from(def.record.count)]
}

/// How long a fleet stays at a place on average, in milliseconds.
fn stay_ms(def: &TrafficDef) -> f64 {
    f64::from(def.record.stay_s) * 1_000.0
}

/// What a trader carries who is on the way when its star system begins to live: the first
/// good that the one place does not use up and that the other one wants.
fn first_cargo(
    catalog: &UniverseCatalog,
    def: &TrafficDef,
    (from, to): (InternId, InternId),
    fleet: &Fleet,
) -> Option<(InternId, u32)> {
    if def.record.does != TrafficWork::Trade {
        return None;
    }
    let (from, to) = (catalog.market_at(from)?, catalog.market_at(to)?);
    let good = (from.shelves.iter())
        .find(|shelf| shelf.per_hour >= 0 && to.shelf(shelf.good).is_some())?
        .good;
    let units = def.hold(fleet.ships.len());
    (units > 0).then_some((good, units))
}
