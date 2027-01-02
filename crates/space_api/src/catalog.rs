//! The star systems of a game with its mods.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::{BuildHasher, Hasher};
use std::ops::Index;

use record_types::{CatalogError, FieldError, FromRecord, ShownText, Value, join};
use sim_core::quat::{DVec3, dot};
use sim_core::rng::{GOLDEN_64, mix64};
use sim_core::{CraftPos, DetQuat, GravityField, InternId, MAX_ORIGIN_MM, Medium};
use vehicle_api::records::{ENCOUNTER, OBJECT, VEHICLE};
use vehicle_api::{HardpointDef, VehicleCatalog};

use crate::SpacePlugins;
use crate::atlas::Growth;
use crate::encounters::OwnEncounters;
use crate::generator::MadeBy;
use crate::market::{DEFAULT_ECONOMY, EconomyDef, GoodDef, MarketDef};
use crate::orbit::{Orbit, Spin};
use crate::records::{
    BODY, BodyKind, BodyRecord, ECONOMY, GALAXY, GOOD, GalaxyRecord, LANE, LOOK, LaneRecord,
    LookRecord, MARKET, MapEntryRecord, MarketRecord, OrbitRecord, POI, PORT, PoiRecord,
    PortRecord, SITE, STATION, SYSTEM, SiteKind, SiteRecord, StationRecord, SystemRecord, TRAFFIC,
    TRAVEL, TrafficRecord, TrafficWork, TransitionKind,
};
use crate::traffic::TrafficDef;
use crate::travel::{DEFAULT_TRAVEL, TravelDef, light_years};

const MM_PER_KM: f64 = 1_000_000.0;

/// The most letters in the name of a file in a game's archives.
const MOST_FILE_NAME: usize = 16;

/// The most letters in the name of a map, because the names of its rooms are
/// longer (`level_data::map::NAME_LEN`).
const MOST_MAP_NAME: usize = 12;

/// The most letters in the name of a copy of an area.
const MOST_COPY_NAME: usize = 32;

/// The most stars that a look can ask for.
const MOST_STARS: u32 = 20_000;

/// Pre-resolved ids of the default travel rules and economy.
const DEFAULT_TRAVEL_ID: InternId = InternId::of(DEFAULT_TRAVEL);
const DEFAULT_ECONOMY_ID: InternId = InternId::of(DEFAULT_ECONOMY);

/// Deterministic fixed-seed hasher for internal lookup indices and caches that are never iterated.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct MixBuildHasher;

#[derive(Default)]
pub(crate) struct MixHasher(u64);

impl BuildHasher for MixBuildHasher {
    type Hasher = MixHasher;

    #[inline]
    fn build_hasher(&self) -> Self::Hasher {
        MixHasher(0)
    }
}

impl Hasher for MixHasher {
    #[inline]
    fn finish(&self) -> u64 {
        mix64(self.0)
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for chunk in bytes.chunks(8) {
            let mut word = [0; 8];
            word[..chunk.len()].copy_from_slice(chunk);
            self.write_u64(u64::from_le_bytes(word));
        }
    }

    #[inline]
    fn write_u8(&mut self, i: u8) {
        self.write_u64(u64::from(i));
    }

    #[inline]
    fn write_u16(&mut self, i: u16) {
        self.write_u64(u64::from(i));
    }

    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.write_u64(u64::from(i));
    }

    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.0 = (self.0.rotate_left(5) ^ i).wrapping_mul(GOLDEN_64);
    }

    #[inline]
    fn write_usize(&mut self, i: usize) {
        self.write_u64(i as u64);
    }
}

pub(crate) type FastMap<K, V> = HashMap<K, V, MixBuildHasher>;

/// Records stored in rising `InternId` order for deterministic iteration, with an O(1) lookup
/// index that is never iterated.
#[derive(Debug, Clone)]
struct Table<T> {
    items: Vec<(InternId, T)>,
    index: FastMap<InternId, usize>,
}

impl<T> Default for Table<T> {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            index: FastMap::default(),
        }
    }
}

impl<T: PartialEq> PartialEq for Table<T> {
    fn eq(&self, other: &Self) -> bool {
        self.items == other.items
    }
}

impl<T> Table<T> {
    fn insert(&mut self, id: InternId, value: T) {
        if let Some(&idx) = self.index.get(&id) {
            self.items[idx].1 = value;
        } else {
            let idx = self.items.len();
            self.items.push((id, value));
            self.index.insert(id, idx);
        }
    }

    #[inline]
    fn get(&self, id: &InternId) -> Option<&T> {
        self.index.get(id).map(|&idx| &self.items[idx].1)
    }

    #[inline]
    fn get_mut(&mut self, id: &InternId) -> Option<&mut T> {
        self.index
            .get(id)
            .copied()
            .map(|idx| &mut self.items[idx].1)
    }

    #[inline]
    fn contains_key(&self, id: &InternId) -> bool {
        self.index.contains_key(id)
    }

    #[inline]
    fn len(&self) -> usize {
        self.items.len()
    }

    #[inline]
    fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    #[inline]
    fn values(&self) -> impl Iterator<Item = &T> {
        self.items.iter().map(|(_, value)| value)
    }

    #[inline]
    fn values_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.items.iter_mut().map(|(_, value)| value)
    }

    fn finish(&mut self) {
        self.items.sort_unstable_by_key(|(id, _)| *id);
        self.index.clear();
        self.index.reserve(self.items.len());
        for (idx, (id, _)) in self.items.iter().enumerate() {
            self.index.insert(*id, idx);
        }
    }
}

impl<T> Index<&InternId> for Table<T> {
    type Output = T;

    #[inline]
    fn index(&self, id: &InternId) -> &Self::Output {
        &self.items[self.index[id]].1
    }
}

/// A galaxy.
#[derive(Debug, Clone, PartialEq)]
pub struct GalaxyDef {
    pub id: InternId,
    /// The id of the record as a text.
    pub name: String,
    pub record: GalaxyRecord,
}

/// A star system with everything in it.
#[derive(Debug, Clone, PartialEq)]
pub struct SystemDef {
    pub id: InternId,
    pub name: String,
    pub record: SystemRecord,
    /// The bodies, the stations and the points of interest of the system. A
    /// parent is always before everything that goes around it.
    pub places: Vec<InternId>,
}

/// A star, a planet, a moon, a belt or a ring.
#[derive(Debug, Clone, PartialEq)]
pub struct BodyDef {
    pub id: InternId,
    pub name: String,
    pub record: BodyRecord,
    radius_mm: i64,
    spin: Option<Spin>,
}

impl BodyDef {
    /// How the body is turned at `galaxy_ms`, along the axes of the system.
    pub fn turned(&self, galaxy_ms: u64) -> DetQuat {
        self.spin
            .map_or(DetQuat::IDENTITY, |spin| spin.at(galaxy_ms))
    }
}

/// A space station.
#[derive(Debug, Clone, PartialEq)]
pub struct StationDef {
    pub id: InternId,
    pub name: String,
    pub record: StationRecord,
    /// How far from its middle its vehicle reaches, in metres.
    pub reach_m: f32,
}

/// What the mods say about a planet of the games' galaxy map. The rest is in the row of
/// `planetary.2da`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MapRow {
    pub name: Option<ShownText>,
    pub model: Option<String>,
    pub icon: Option<String>,
}

/// A place on a body or in a station where an area is.
#[derive(Debug, Clone, PartialEq)]
pub struct SiteDef {
    pub id: InternId,
    pub name: String,
    /// The name of the area: the module or the map, and for a copy of one also the name of the
    /// copy ([`sim_core::campaign::copy_of_area`]). No two places with the same name here are
    /// different areas.
    pub area: String,
    pub record: SiteRecord,
    /// The body or the station that has the site. Nobody can reach a site that
    /// no record lists.
    pub of: InternId,
}

/// A way between two star systems.
#[derive(Debug, Clone, PartialEq)]
pub struct LaneDef {
    pub id: InternId,
    pub name: String,
    pub record: LaneRecord,
    /// The systems that it joins.
    pub systems: [InternId; 2],
}

/// A docking port of a station.
#[derive(Debug, Clone, PartialEq)]
pub struct PortDef {
    pub id: InternId,
    pub name: String,
    pub record: PortRecord,
}

/// A point of interest.
#[derive(Debug, Clone, PartialEq)]
pub struct PoiDef {
    pub id: InternId,
    pub name: String,
    pub record: PoiRecord,
}

/// How a system or a body looks.
#[derive(Debug, Clone, PartialEq)]
pub struct LookDef {
    pub id: InternId,
    pub name: String,
    pub record: LookRecord,
}

/// What a place is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaceKind {
    Body(BodyKind),
    Station,
    Poi,
}

/// How a place moves.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Path {
    /// It stays this far from its parent, in millimetres.
    Fixed([i64; 3]),
    Orbit(Orbit),
}

/// Something in a system that has a place: a body, a station or a point of
/// interest.
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub id: InternId,
    /// The id of the record as a text.
    pub name: String,
    pub kind: PlaceKind,
    pub system: InternId,
    /// What it goes around. A star of the system has nothing.
    pub parent: Option<InternId>,
    /// Ships that are closer than this to it move along with it, in
    /// millimetres.
    pub space_radius_mm: i64,
    path: Path,
    /// Whether `parent` is a known place in the catalog.
    has_parent: bool,
    /// Pre-resolved economy id of this place's star system.
    economy: InternId,
}

/// The star systems of a game, by the numbers of their records.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UniverseCatalog {
    galaxies: BTreeMap<InternId, GalaxyDef>,
    systems: Table<SystemDef>,
    bodies: Table<BodyDef>,
    stations: Table<StationDef>,
    sites: BTreeMap<InternId, SiteDef>,
    lanes: BTreeMap<InternId, LaneDef>,
    /// Lanes leaving each system, in rising lane-id order: `(lane_id, destination_system)`.
    lanes_from_system: FastMap<InternId, Vec<(InternId, InternId)>>,
    ports: BTreeMap<InternId, PortDef>,
    pois: BTreeMap<InternId, PoiDef>,
    looks: BTreeMap<InternId, LookDef>,
    travels: BTreeMap<InternId, TravelDef>,
    /// Pre-resolved travel-rules id for each system.
    travel_of: FastMap<InternId, InternId>,
    goods: BTreeMap<InternId, GoodDef>,
    markets: Table<MarketDef>,
    /// Index into `markets` for each place that has one.
    market_of: FastMap<InternId, usize>,
    economies: BTreeMap<InternId, EconomyDef>,
    /// Whether any economy in this catalog has mod changes.
    any_economy_changes: bool,
    traffic: Table<TrafficDef>,
    places: Table<Place>,
    encounters: OwnEncounters,
    /// By the rows of `planetary.2da`.
    map_rows: BTreeMap<u8, MapRow>,
    wants: Wants,
    /// How more generated systems come in.
    pub(crate) growth: Growth,
}

/// The records that are needed only until the catalog is whole.
#[derive(Debug, Clone, Default, PartialEq)]
struct Wants {
    markets: BTreeMap<InternId, MarketRecord>,
}

/// The kind in the id of a record, such as `system`.
pub(crate) fn kind_of(name: &str) -> &str {
    (name.split_once(':'))
        .and_then(|(_, path)| path.split_once('/'))
        .map_or("", |(kind, _)| kind)
}

/// Collects what is wrong with the records.
#[derive(Default)]
struct Faults {
    errors: Vec<CatalogError>,
    /// The records that could not be read. They exist, so a name that leads to
    /// one of them is no second mistake.
    unread: BTreeSet<InternId>,
}

impl Faults {
    fn add(&mut self, record: &str, path: impl Into<String>, says: impl Into<String>) {
        self.errors.push(CatalogError {
            record: record.to_string(),
            field: FieldError::new(path, says),
        });
    }

    /// The number of the record `name`, which the field `path` of `record`
    /// names. It has to be of one of `kinds`. `known` says which records there
    /// are.
    fn find(
        &mut self,
        record: &str,
        path: &str,
        name: &str,
        kinds: &[&str],
        known: impl Fn(InternId) -> bool,
    ) -> Option<InternId> {
        let id = InternId::of(name);
        if !kinds.contains(&kind_of(name)) {
            let kinds = kinds.join(" or ");
            self.add(
                record,
                path,
                format!("`{name}` is not the id of a {kinds} record"),
            );
            return None;
        }
        if known(id) {
            return Some(id);
        }
        if !self.unread.contains(&id) {
            let kind = kind_of(name);
            self.add(record, path, format!("there is no {kind} record `{name}`"));
        }
        None
    }
}

impl Faults {
    /// Checks the fight in open space that the field `path` of `record` names.
    fn find_fight(&mut self, record: &str, path: &str, name: &str, vehicles: &VehicleCatalog) {
        let fight = |id: InternId| vehicles.encounter(id);
        let known = |id: InternId| fight(id).is_some();
        let found = self.find(record, path, name, &[ENCOUNTER], known);
        if (found.and_then(fight)).is_some_and(|fight| fight.record.ship.is_some()) {
            let says = format!("`{name}` is a fight in a module and not in open space");
            self.add(record, path, says);
        }
    }
}

/// A number of kilometres in millimetres. A place has to be within
/// [`MAX_ORIGIN_MM`] of its star.
fn mm(km: f64) -> Option<i64> {
    let mm = (km * MM_PER_KM).round();
    (mm.abs() <= MAX_ORIGIN_MM as f64).then_some(mm as i64)
}

/// A distance that has to be more than 0.
fn distance(km: f64, path: &str) -> Result<i64, FieldError> {
    mm(km)
        .filter(|mm| *mm > 0)
        .ok_or_else(|| FieldError::new(path, "expected more than 0 km and at most 9,000,000,000"))
}

/// The way of a place around its parent.
fn path(orbit: Option<&OrbitRecord>, at_km: [f64; 3]) -> Result<Path, FieldError> {
    if let Some(orbit) = orbit {
        if at_km != [0.0; 3] {
            return Err(FieldError::new(
                "at_km",
                "a place has an orbit or stands at one spot, and not both",
            ));
        }
        distance(orbit.radius_km, "orbit.radius_km")?;
        return Orbit::new(orbit, "orbit").map(Path::Orbit);
    }
    let far = || FieldError::new("at_km", "the place is more than 9,000,000,000 km away");
    let at = at_km.map(mm);
    let [Some(x), Some(y), Some(z)] = at else {
        return Err(far());
    };
    Ok(Path::Fixed([x, y, z]))
}

/// Reads the records of one kind. `make` turns a record into its checked form.
type Read<'a, T, D> = &'a dyn Fn(InternId, &str, T) -> Result<D, FieldError>;

fn read<T: FromRecord, D>(
    id: InternId,
    name: &str,
    value: &Value,
    into: &mut BTreeMap<InternId, D>,
    make: Read<'_, T, D>,
) -> Result<(), FieldError> {
    let made = make(id, name, T::read(value, "")?)?;
    into.insert(id, made);
    Ok(())
}

fn read_table<T: FromRecord, D>(
    id: InternId,
    name: &str,
    value: &Value,
    into: &mut Table<D>,
    make: Read<'_, T, D>,
) -> Result<(), FieldError> {
    let made = make(id, name, T::read(value, "")?)?;
    into.insert(id, made);
    Ok(())
}

impl UniverseCatalog {
    /// Reads and checks `records`, which are the ids and the merged fields. The
    /// records of other kinds are left out. `vehicles` has the vehicles that the
    /// stations are and the fights that wait on the lanes and at the points of interest, and
    /// `plugins` the travel rules, the economies and the encounters of the engine and its mods.
    /// Every wrong record is reported, and not only the first one.
    pub fn build<'a>(
        records: impl IntoIterator<Item = (&'a str, &'a Value)>,
        vehicles: &VehicleCatalog,
        plugins: &SpacePlugins,
    ) -> Result<Self, Vec<CatalogError>> {
        let mut all = Self {
            encounters: plugins.encounters.clone(),
            ..Self::default()
        };
        let mut faults = Faults::default();
        let mut names: BTreeMap<InternId, &str> = BTreeMap::new();
        for (name, value) in records {
            let id = InternId::of(name);
            if let Some(other) = names.insert(id, name).filter(|other| *other != name) {
                faults.add(
                    name,
                    "",
                    format!("its name gets the same number as `{other}`. Give it another name"),
                );
                continue;
            }
            if let Err(field) = all.read_one(id, name, value, plugins) {
                faults.unread.insert(id);
                faults.errors.push(CatalogError {
                    record: name.to_string(),
                    field,
                });
            }
        }
        all.join(vehicles, &mut faults);
        if faults.errors.is_empty() {
            Ok(all)
        } else {
            faults.errors.sort_by(|a, b| a.record.cmp(&b.record));
            Err(faults.errors)
        }
    }

    fn read_one(
        &mut self,
        id: InternId,
        name: &str,
        value: &Value,
        plugins: &SpacePlugins,
    ) -> Result<(), FieldError> {
        let own = name.to_string();
        match kind_of(name) {
            GALAXY => read(id, name, value, &mut self.galaxies, &|id, _, record| {
                Ok(GalaxyDef {
                    id,
                    name: own.clone(),
                    record,
                })
            }),
            SYSTEM => read_table(id, name, value, &mut self.systems, &|id, _, record| {
                Ok(SystemDef {
                    id,
                    name: own.clone(),
                    record,
                    places: Vec::new(),
                })
            }),
            BODY => read_table(id, name, value, &mut self.bodies, &body),
            STATION => read_table(id, name, value, &mut self.stations, &|id, _, record| {
                Ok(StationDef {
                    id,
                    name: own.clone(),
                    record,
                    reach_m: 0.0,
                })
            }),
            SITE => read(id, name, value, &mut self.sites, &site),
            LANE => read(id, name, value, &mut self.lanes, &|id, _, record| {
                Ok(LaneDef {
                    id,
                    name: own.clone(),
                    record,
                    systems: [InternId::NONE; 2],
                })
            }),
            PORT => read(id, name, value, &mut self.ports, &|id, _, record| {
                Ok(PortDef {
                    id,
                    name: own.clone(),
                    record,
                })
            }),
            POI => read(id, name, value, &mut self.pois, &|id, _, record| {
                Ok(PoiDef {
                    id,
                    name: own.clone(),
                    record,
                })
            }),
            LOOK => read(id, name, value, &mut self.looks, &look),
            TRAVEL => {
                let travel = TravelDef::read(id, name, value, &plugins.travels)?;
                self.travels.insert(id, travel);
                Ok(())
            }
            GOOD => read(id, name, value, &mut self.goods, &|id, _, record| {
                Ok(GoodDef {
                    id,
                    name: own.clone(),
                    record,
                })
            }),
            MARKET => {
                let record = FromRecord::read(value, "")?;
                let market = MarketDef::read(id, name, &record)?;
                self.markets.insert(id, market);
                self.wants.markets.insert(id, record);
                Ok(())
            }
            ECONOMY => {
                let economy = EconomyDef::read(id, name, value, &plugins.economies)?;
                self.economies.insert(id, economy);
                Ok(())
            }
            TRAFFIC => read_table(id, name, value, &mut self.traffic, &TrafficDef::read),
            _ => Ok(()),
        }
    }

    /// Follows every name in a record to the record that it means, and puts the
    /// places of each system in order.
    fn join(&mut self, vehicles: &VehicleCatalog, faults: &mut Faults) {
        self.systems.finish();
        self.bodies.finish();
        self.stations.finish();
        self.markets.finish();
        self.traffic.finish();
        self.find_places(faults);
        self.find_systems(faults);
        self.find_sites(faults);
        self.find_travels(faults);
        self.find_lanes(vehicles, faults);
        self.find_encounters(vehicles, faults);
        self.find_ports(vehicles, faults);
        self.find_markets(faults);
        self.find_traffic(vehicles, faults);
        self.check_settled(vehicles, faults);
    }

    /// Makes a [`Place`] of every body, station and point of interest. Their
    /// systems are not known yet.
    fn find_places(&mut self, faults: &mut Faults) {
        let mut places = Table::default();
        let known = |id: InternId| self.bodies.contains_key(&id);
        let mut add = |faults: &mut Faults,
                       (id, name, kind): (InternId, &str, PlaceKind),
                       parent: Option<&str>,
                       path: Result<Path, FieldError>,
                       space_radius: Result<i64, FieldError>| {
            let parent = match parent {
                Some(parent) => match faults.find(name, "parent", parent, &[BODY], known) {
                    Some(parent) => Some(parent),
                    None => {
                        faults.unread.insert(id);
                        return;
                    }
                },
                None => None,
            };
            match (path, space_radius) {
                (Ok(path), Ok(space_radius_mm)) => {
                    places.insert(
                        id,
                        Place {
                            id,
                            name: name.to_string(),
                            kind,
                            system: InternId::NONE,
                            parent,
                            space_radius_mm,
                            path,
                            has_parent: false,
                            economy: InternId::NONE,
                        },
                    );
                }
                (path, space_radius) => {
                    faults.unread.insert(id);
                    let fields = [path.err(), space_radius.err()];
                    faults
                        .errors
                        .extend(fields.into_iter().flatten().map(|field| CatalogError {
                            record: name.to_string(),
                            field,
                        }));
                }
            }
        };
        let radius = |km: f64, path: &str| {
            mm(km).filter(|mm| *mm >= 0).ok_or_else(|| {
                FieldError::new(path, "expected at least 0 km and at most 9,000,000,000")
            })
        };
        for body in self.bodies.values() {
            let record = &body.record;
            add(
                faults,
                (body.id, &body.name, PlaceKind::Body(record.kind)),
                record.parent.as_deref(),
                path(record.orbit.as_ref(), record.at_km),
                radius(record.space_radius_km, "space_radius_km"),
            );
        }
        for station in self.stations.values() {
            let record = &station.record;
            add(
                faults,
                (station.id, &station.name, PlaceKind::Station),
                Some(&record.parent),
                path(record.orbit.as_ref(), record.at_km),
                radius(record.space_radius_km, "space_radius_km"),
            );
        }
        for poi in self.pois.values() {
            let record = &poi.record;
            add(
                faults,
                (poi.id, &poi.name, PlaceKind::Poi),
                Some(&record.parent),
                path(record.orbit.as_ref(), record.at_km),
                radius(record.radius_km, "radius_km"),
            );
        }
        places.finish();
        for (_, place) in &mut places.items {
            let has_parent = place.parent.is_some_and(|p| places.index.contains_key(&p));
            place.has_parent = has_parent;
        }
        self.places = places;
    }

    /// Finds out which system each place belongs to. The way leads from the
    /// place over its parents to a star that a system lists.
    fn find_systems(&mut self, faults: &mut Faults) {
        let mut roots: BTreeMap<InternId, InternId> = BTreeMap::new();
        for system in self.systems.values() {
            if system.record.stars.is_empty() {
                faults.add(&system.name, "stars", "a system has at least one star");
            }
            if let Some(galaxy) = &system.record.galaxy {
                let known = |id: InternId| self.galaxies.contains_key(&id);
                faults.find(&system.name, "galaxy", galaxy, &[GALAXY], known);
            }
            if let Some(look) = &system.record.look {
                let known = |id: InternId| self.looks.contains_key(&id);
                faults.find(&system.name, "look", look, &[LOOK], known);
            }
            for (nth, star) in system.record.stars.iter().enumerate() {
                let field = format!("stars[{nth}]");
                let known = |id: InternId| self.bodies.contains_key(&id);
                let Some(id) = faults.find(&system.name, &field, star, &[BODY], known) else {
                    continue;
                };
                if self.bodies[&id].record.kind != BodyKind::Star {
                    faults.add(&system.name, &field, format!("`{star}` is no star"));
                }
                if let Some(other) = roots.insert(id, system.id) {
                    let other = &self.systems[&other].name;
                    faults.add(
                        &system.name,
                        &field,
                        format!("the star belongs to the system `{other}` already"),
                    );
                }
            }
        }
        // How many steps each place is away from its star, so that a parent
        // comes before what goes around it.
        let mut found: Vec<(InternId, usize, InternId)> = Vec::new();
        for place in self.places.values() {
            let (mut at, mut steps, mut reach) = (place, 0, place.furthest_mm());
            let system = loop {
                if let Some(system) = roots.get(&at.id) {
                    break Some(*system);
                }
                let Some(parent) = at.parent else {
                    let says = match place.kind {
                        PlaceKind::Body(BodyKind::Star) => {
                            "no system lists this star, and it has no parent"
                        }
                        _ if at.id == place.id => "it needs a parent",
                        _ => "nothing that it goes around belongs to a system",
                    };
                    faults.add(&place.name, "parent", says);
                    break None;
                };
                let Some(next) = self.places.get(&parent) else {
                    // The parent has a message of its own.
                    break None;
                };
                if matches!(next.kind, PlaceKind::Body(BodyKind::Belt | BodyKind::Ring)) {
                    faults.add(
                        &at.name,
                        "parent",
                        "nothing can go around a belt or a ring. Name the body in its middle",
                    );
                    break None;
                }
                steps += 1;
                if steps > self.places.len() {
                    faults.add(&place.name, "parent", "it goes around itself");
                    break None;
                }
                at = next;
                reach += at.furthest_mm();
            };
            if reach > MAX_ORIGIN_MM as f64 {
                faults.add(
                    &place.name,
                    "",
                    "the place is more than 9,000,000,000 km from the middle of its system",
                );
            }
            if let Some(system) = system {
                found.push((system, steps, place.id));
            }
        }
        found.sort_unstable();
        for (system, _, place) in found {
            if let Some(place) = self.places.get_mut(&place) {
                place.system = system;
            }
            if let Some(system) = self.systems.get_mut(&system) {
                system.places.push(place);
            }
        }
    }

    /// Gives every site its body or its station, and checks the looks of the
    /// bodies.
    fn find_sites(&mut self, faults: &mut Faults) {
        let mut owners: BTreeMap<InternId, InternId> = BTreeMap::new();
        let stations = (self.stations.values()).map(|def| (def.id, &def.name, &def.record.sites));
        let bodies = (self.bodies.values()).map(|def| (def.id, &def.name, &def.record.sites));
        for (id, name, sites) in stations.chain(bodies) {
            for (nth, site) in sites.iter().enumerate() {
                let field = format!("sites[{nth}]");
                let known = |id: InternId| self.sites.contains_key(&id);
                let Some(site) = faults.find(name, &field, site, &[SITE], known) else {
                    continue;
                };
                if owners.insert(site, id).is_some() {
                    faults.add(name, &field, "another place has this site already");
                }
            }
        }
        let mut on_map: BTreeMap<u8, &str> = BTreeMap::new();
        let bodies = (self.bodies.values()).map(|def| (&def.name, &def.record.map_rows));
        let stations = (self.stations.values()).map(|def| (&def.name, &def.record.map_rows));
        for (name, rows) in bodies.chain(stations) {
            for (nth, row) in rows.iter().enumerate() {
                if let Some(other) = on_map.insert(*row, name) {
                    let why = format!("`{other}` has the row {row} of the galaxy map already");
                    faults.add(name, format!("map_rows[{nth}]"), why);
                }
            }
        }
        for body in self.bodies.values() {
            let rocks = matches!(body.record.kind, BodyKind::Belt | BodyKind::Ring);
            if rocks && !body.record.sites.is_empty() {
                faults.add(&body.name, "sites", "a belt or a ring has no areas");
            }
            if let Some(look) = &body.record.look {
                let known = |id: InternId| self.looks.contains_key(&id);
                faults.find(&body.name, "look", look, &[LOOK], known);
            }
        }
        for (site, owner) in owners {
            if let Some(site) = self.sites.get_mut(&site) {
                site.of = owner;
            }
        }
    }

    /// Checks the travel rules and the economies that the galaxies name, and pre-resolves each
    /// system's travel rules and each place's economy.
    fn find_travels(&mut self, faults: &mut Faults) {
        for galaxy in self.galaxies.values() {
            if let Some(economy) = &galaxy.record.economy {
                let known = |id: InternId| self.economies.contains_key(&id);
                faults.find(&galaxy.name, "economy", economy, &[ECONOMY], known);
            }
            if let Some(travel) = &galaxy.record.travel {
                let known = |id: InternId| self.travels.contains_key(&id);
                faults.find(&galaxy.name, "travel", travel, &[TRAVEL], known);
            }
        }
        self.travel_of.clear();
        self.travel_of.reserve(self.systems.len());
        let mut economy_of: FastMap<InternId, InternId> = FastMap::default();
        economy_of.reserve(self.systems.len());
        for system in self.systems.values() {
            let galaxy = system
                .record
                .galaxy
                .as_deref()
                .and_then(|name| self.galaxies.get(&InternId::of(name)));
            let travel = galaxy
                .and_then(|g| g.record.travel.as_deref())
                .map_or(DEFAULT_TRAVEL_ID, InternId::of);
            let economy = galaxy
                .and_then(|g| g.record.economy.as_deref())
                .map_or(DEFAULT_ECONOMY_ID, InternId::of);
            self.travel_of.insert(system.id, travel);
            economy_of.insert(system.id, economy);
        }
        for place in self.places.values_mut() {
            if let Some(&economy) = economy_of.get(&place.system) {
                place.economy = economy;
            }
        }
        self.any_economy_changes = self.economies.values().any(EconomyDef::has_changes);
    }

    /// Finds out which systems each lane joins, and checks the fight that waits on it.
    fn find_lanes(&mut self, vehicles: &VehicleCatalog, faults: &mut Faults) {
        let mut joined = Vec::new();
        for lane in self.lanes.values() {
            if lane.record.danger_thousandths > 1_000 {
                faults.add(
                    &lane.name,
                    "danger_thousandths",
                    "it goes from 0 to 1000 thousandths",
                );
            }
            if let Some(ambush) = &lane.record.ambush {
                faults.find_fight(&lane.name, "ambush", ambush, vehicles);
            }
            let known = |id: InternId| {
                self.systems.contains_key(&id)
                    || self.bodies.contains_key(&id)
                    || self.stations.contains_key(&id)
            };
            let kinds = [SYSTEM, BODY, STATION];
            let from = faults.find(&lane.name, "from", &lane.record.from, &kinds, known);
            let to = faults.find(&lane.name, "to", &lane.record.to, &kinds, known);
            let (Some(from), Some(to)) = (from, to) else {
                continue;
            };
            let system = |id: InternId| {
                (self.places.get(&id).map(|place| place.system))
                    .or_else(|| self.systems.get(&id).map(|system| system.id))
                    .filter(|system| system.is_some())
            };
            if let (Some(from), Some(to)) = (system(from), system(to)) {
                if from == to {
                    faults.add(&lane.name, "to", "a lane joins two different systems");
                }
                joined.push((lane.id, [from, to]));
            }
        }
        for (lane, systems) in joined {
            if let Some(lane) = self.lanes.get_mut(&lane) {
                lane.systems = systems;
            }
        }
        self.lanes_from_system.clear();
        for lane in self.lanes.values() {
            let [from, to] = lane.systems;
            if from.is_some() {
                self.lanes_from_system
                    .entry(from)
                    .or_default()
                    .push((lane.id, to));
            }
            if to.is_some() && to != from && !lane.record.one_way {
                self.lanes_from_system
                    .entry(to)
                    .or_default()
                    .push((lane.id, from));
            }
        }
    }

    /// Checks the ships that wait at the points of interest.
    fn find_encounters(&self, vehicles: &VehicleCatalog, faults: &mut Faults) {
        for poi in self.pois.values() {
            if let Some(fight) = &poi.record.encounter {
                faults.find_fight(&poi.name, "encounter", fight, vehicles);
            }
            if poi.record.again_h.is_some_and(|hours| hours <= 0.0) {
                faults.add(&poi.name, "again_h", "expected more than 0 hours");
            }
            let most_km = poi.record.radius_km;
            let is_right = |km: f64| km > 0.0 && km <= most_km;
            if !poi.record.arrive_km.is_none_or(is_right) {
                let says = "expected more than 0 km and at most `radius_km`";
                faults.add(&poi.name, "arrive_km", says);
            }
            if let Err(found) = poi.record.check_objects() {
                faults.add(&poi.name, &found.path, found.says);
            }
            for (name, objects) in &poi.record.objects {
                let path = join(&join("objects", name), "object");
                let object = |id: InternId| {
                    (vehicles.vehicle(id)).is_some_and(|vehicle| vehicle.object.is_some())
                };
                faults.find(&poi.name, &path, &objects.object, &[OBJECT], object);
            }
        }
    }

    /// Finds the place of every market and the usual prices of its goods.
    fn find_markets(&mut self, faults: &mut Faults) {
        self.market_of.clear();
        self.market_of.reserve(self.markets.len());
        for (idx, (_, market)) in self.markets.items.iter_mut().enumerate() {
            let Some(record) = self.wants.markets.get(&market.id) else {
                continue;
            };
            let known =
                |id: InternId| self.bodies.contains_key(&id) || self.stations.contains_key(&id);
            if let Some(at) = faults.find(&market.name, "at", &record.at, &[BODY, STATION], known) {
                market.at = at;
                if self.market_of.insert(at, idx).is_some() {
                    faults.add(&market.name, "at", "the place has another market already");
                }
            }
            for (own, shelf) in &record.goods {
                let field = format!("goods.{own}.good");
                let known = |id: InternId| self.goods.contains_key(&id);
                let good = faults.find(&market.name, &field, &shelf.good, &[GOOD], known);
                let price = good.and_then(|good| Some(self.goods.get(&good)?.record.price));
                let mut shelves = market.shelves.iter_mut();
                if let (Some(good), Some(price)) = (good, price)
                    && let Some(shelf) = shelves.find(|shelf| shelf.good == good)
                {
                    shelf.price = price;
                }
            }
        }
        self.wants = Wants::default();
    }

    /// Checks what the galaxies say about the places that a generator makes. The records for
    /// these places are made only when a ship comes near, so nobody would hear of a mistake
    /// before.
    fn check_settled(&self, vehicles: &VehicleCatalog, faults: &mut Faults) {
        for galaxy in self.galaxies.values() {
            let Some(settled) = &galaxy.record.settled else {
                continue;
            };
            let entry = |kind: &str, name: &str| join(&join("settled", kind), name);
            let mut wrong = |entry: &str, found: FieldError| {
                faults.add(&galaxy.name, join(entry, &found.path), found.says);
            };
            let shares = (settled.areas.iter())
                .map(|(name, area)| (entry("areas", name), area.share))
                .chain(
                    (settled.markets.iter())
                        .map(|(name, market)| (entry("markets", name), market.share)),
                );
            for (entry, share) in shares {
                if !(0.0..=1.0).contains(&share) {
                    let says = format!("it is {share} and must be 0 to 1");
                    wrong(&entry, FieldError::new("share", says));
                }
            }
            for (name, area) in &settled.areas {
                let entry = join(&entry("areas", name), "site");
                if area.site.copy.is_some() {
                    let says = "each place gets a copy of its own. Leave the field out";
                    wrong(&entry, FieldError::new("copy", says));
                } else if let Err(found) = site(InternId::NONE, name, area.site.clone()) {
                    wrong(&entry, found);
                }
            }
            for (name, market) in &settled.markets {
                let entry = entry("markets", name);
                let record = MarketRecord {
                    at: String::new(),
                    goods: market.goods.clone(),
                };
                if let Err(found) = MarketDef::read(InternId::NONE, name, &record) {
                    wrong(&entry, found);
                }
                for (own, shelf) in &market.goods {
                    if !self.goods.contains_key(&InternId::of(&shelf.good)) {
                        let field = format!("goods.{own}.good");
                        let says = format!("there is no good record `{}`", shelf.good);
                        wrong(&entry, FieldError::new(field, says));
                    }
                }
            }
            for (name, traffic) in &settled.traffic {
                let entry = entry("traffic", name);
                if !traffic.places.is_empty() || traffic.always {
                    let field = if traffic.always { "always" } else { "places" };
                    let says = "the ships fly between the markets of a sector as soon as somebody \
                                comes there. Leave the field out";
                    wrong(&entry, FieldError::new(field, says));
                    continue;
                }
                let record = TrafficRecord {
                    places: vec![String::new(); 2],
                    ..traffic.clone()
                };
                match TrafficDef::read(InternId::NONE, name, record) {
                    Ok(mut def) => {
                        (def.find_ship(vehicles).into_iter())
                            .for_each(|found| wrong(&entry, found));
                    }
                    Err(found) => wrong(&entry, found),
                }
            }
        }
    }

    /// Finds the ships and the places of the ships that fly on their own.
    fn find_traffic(&mut self, vehicles: &VehicleCatalog, faults: &mut Faults) {
        for traffic in self.traffic.values_mut() {
            for field in traffic.find_ship(vehicles) {
                faults.errors.push(CatalogError {
                    record: traffic.name.clone(),
                    field,
                });
            }
            for (nth, place) in traffic.record.places.iter().enumerate() {
                let field = format!("places[{nth}]");
                let known =
                    |id: InternId| self.bodies.contains_key(&id) || self.stations.contains_key(&id);
                let found = faults.find(&traffic.name, &field, place, &[BODY, STATION], known);
                let Some(id) = found else { continue };
                if traffic.record.does == TrafficWork::Trade && !self.market_of.contains_key(&id) {
                    faults.add(
                        &traffic.name,
                        &field,
                        format!("`{place}` has no market, so nobody can trade there"),
                    );
                }
                if traffic.places.contains(&id) {
                    faults.add(&traffic.name, &field, "the place is in the list twice");
                    continue;
                }
                traffic.places.push(id);
            }
        }
    }

    /// Finds the vehicle of every station, and checks that each port is a dock port of its
    /// station and leads to an area of it. It also reads the ships of the story.
    fn find_ports(&mut self, vehicles: &VehicleCatalog, faults: &mut Faults) {
        for station in self.stations.values_mut() {
            if let Some(vehicle) = &station.record.vehicle {
                let known = |id: InternId| vehicles.vehicle(id).is_some();
                let found = faults.find(&station.name, "vehicle", vehicle, &[VEHICLE], known);
                let vehicle = found.and_then(|id| vehicles.vehicle(id));
                station.reach_m = vehicle.map_or(0.0, |vehicle| vehicle.reach);
            }
            if let Some(ship) = &station.record.first_ship {
                let known = |id: InternId| vehicles.vehicle(id).is_some();
                faults.find(&station.name, "first_ship", ship, &[VEHICLE], known);
            }
        }
        for site in self.sites.values() {
            for (nth, story) in site.record.story_ships.iter().enumerate() {
                let path = |field: &str| format!("story_ships[{nth}].{field}");
                // A project can use the star systems of a game without its ships. The site then
                // has no such ship.
                let known = |_: InternId| true;
                faults.find(&site.name, &path("ship"), &story.ship, &[VEHICLE], known);
                if story.global.is_empty() {
                    let says = "a variable of the game's scripts has a name".to_string();
                    faults.add(&site.name, path("global"), says);
                }
            }
        }
        for port in self.ports.values() {
            let known = |id: InternId| self.stations.contains_key(&id);
            let named = &port.record.station;
            let station = faults.find(&port.name, "station", named, &[STATION], known);
            let vehicle = (station.and_then(|station| self.stations.get(&station)))
                .and_then(|station| station.record.vehicle.as_deref())
                .and_then(|vehicle| vehicles.vehicle(InternId::of(vehicle)));
            if let Some(vehicle) = vehicle {
                let hardpoint = (vehicle.hardpoints.iter())
                    .find(|hardpoint| hardpoint.name == port.record.hardpoint);
                if !hardpoint.is_some_and(HardpointDef::is_dock) {
                    faults.add(
                        &port.name,
                        "hardpoint",
                        format!(
                            "the station's vehicle `{}` has no dock port of this name",
                            vehicle.name
                        ),
                    );
                }
            } else if station.is_some() {
                faults.add(
                    &port.name,
                    "station",
                    "the station has no vehicle, so it has no ports",
                );
            }
            if port.record.door.is_some() && port.record.at.is_some() {
                let says =
                    "the port has the field `door` already, and it needs only one of the two";
                faults.add(&port.name, "at", says);
            }
            let place = (port.record.at).map(|at| CraftPos::from_metres(at.map(f64::from)));
            if place.is_some_and(|place| place.is_none()) {
                faults.add(&port.name, "at", "the place is out of the reach of an area");
            }
            if !(-360.0..=360.0).contains(&port.record.facing_deg) {
                let says = "the direction is between -360 and 360 degrees";
                faults.add(&port.name, "facing_deg", says);
            }
            let Some(site) = &port.record.site else {
                continue;
            };
            let known = |id: InternId| self.sites.contains_key(&id);
            let site = faults.find(&port.name, "site", site, &[SITE], known);
            if let (Some(station), Some(site)) = (station, site)
                && self.sites[&site].of != station
            {
                faults.add(&port.name, "site", "the site is not one of the station's");
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.systems.is_empty()
    }

    pub fn galaxies(&self) -> impl Iterator<Item = &GalaxyDef> {
        self.galaxies.values()
    }

    pub fn galaxy(&self, id: InternId) -> Option<&GalaxyDef> {
        self.galaxies.get(&id)
    }

    /// The galaxies that a generator fills.
    pub fn generated_galaxies(&self) -> impl Iterator<Item = (&GalaxyDef, &str)> {
        (self.galaxies()).filter_map(|galaxy| Some((galaxy, galaxy.record.generator.as_deref()?)))
    }

    pub fn systems(&self) -> impl Iterator<Item = &SystemDef> {
        self.systems.values()
    }

    pub fn system(&self, id: InternId) -> Option<&SystemDef> {
        self.systems.get(&id)
    }

    /// The id of the galaxy's record as a text, and what makes its systems.
    pub fn made_by(&self, galaxy: InternId) -> Option<(&str, MadeBy)> {
        let galaxy = self.galaxy(galaxy)?;
        let record = &galaxy.record;
        let made_by = MadeBy {
            generator: record.generator.clone()?,
            version: record.generator_version,
            seed: record.seed,
        };
        Some((&galaxy.name, made_by))
    }

    pub fn body(&self, id: InternId) -> Option<&BodyDef> {
        self.bodies.get(&id)
    }

    pub fn station(&self, id: InternId) -> Option<&StationDef> {
        self.stations.get(&id)
    }

    /// Decides which ships are at the points of interest.
    pub fn encounters(&self) -> &OwnEncounters {
        &self.encounters
    }

    pub fn poi(&self, id: InternId) -> Option<&PoiDef> {
        self.pois.get(&id)
    }

    pub fn sites(&self) -> impl Iterator<Item = &SiteDef> {
        self.sites.values()
    }

    pub fn site(&self, id: InternId) -> Option<&SiteDef> {
        self.sites.get(&id)
    }

    /// The sites of a body or a station, in the order of its record.
    pub fn sites_of(&self, place: InternId) -> impl Iterator<Item = &SiteDef> {
        let of_body = self.bodies.get(&place).map(|def| &def.record.sites);
        let of_station = self.stations.get(&place).map(|def| &def.record.sites);
        (of_body.or(of_station).into_iter().flatten())
            .filter_map(|name| self.sites.get(&InternId::of(name)))
    }

    /// The sites where ships can land, by the numbers of their names.
    pub fn landable(&self) -> impl Iterator<Item = &SiteDef> {
        (self.sites.values()).filter(|site| site.of.is_some() && !site.record.landings.is_empty())
    }

    /// The site where ships can land in the area `area`, which is a module, a map, or a copy of
    /// one ([`SiteDef::area`]).
    pub fn landable_in(&self, area: &str) -> Option<&SiteDef> {
        self.landable()
            .find(|site| site.area.eq_ignore_ascii_case(area))
    }

    /// How things fall in the area `area`, and what it is filled with, when the record of a site
    /// says that it is not as in the KOTOR games.
    pub fn physics_in(&self, area: &str) -> Option<(GravityField, Medium)> {
        (self.sites.values())
            .filter(|site| site.area.eq_ignore_ascii_case(area))
            .map(|site| {
                let medium = Medium::from(site.record.medium);
                (site.record.gravity_field(), medium)
            })
            .find(|physics| *physics != (GravityField::NORMAL, Medium::Air))
    }

    /// The sites that the galaxy map of KOTOR can offer, each with what its
    /// record says about the map. A site that no place lists is not among them.
    pub fn on_galaxy_map(&self) -> impl Iterator<Item = (&SiteDef, &MapEntryRecord)> {
        (self.sites.values())
            .filter(|site| site.of.is_some())
            .filter_map(|site| Some((site, site.record.galaxy_map.as_ref()?)))
    }

    /// What the mods say about the planet in the row `row` of `planetary.2da`.
    pub fn map_row(&self, row: u8) -> Option<&MapRow> {
        self.map_rows.get(&row)
    }

    /// This catalogue with what the mods say about the planets of the games' galaxy map.
    /// `is_changed` tells whether a mod wrote a field of a record.
    #[must_use]
    pub fn with_map_rows(mut self, is_changed: impl Fn(&str, &str) -> bool) -> Self {
        self.map_rows.clear();
        let bodies = (self.bodies.values()).map(|def| {
            let record = &def.record;
            let look = record.look.as_deref();
            (&def.name, &record.name, look, &record.map_rows)
        });
        let stations = (self.stations.values())
            .map(|def| (&def.name, &def.record.name, None, &def.record.map_rows));
        for (id, name, look, rows) in bodies.chain(stations) {
            if rows.is_empty() {
                continue;
            }
            let look = self.look(look).map(|look| {
                let of_look = |field: &str| is_changed(id, "look") || is_changed(&look.name, field);
                let model = look.record.model.clone().filter(|_| of_look("model"));
                (model, look.record.icon.clone().filter(|_| of_look("icon")))
            });
            let (model, icon) = look.unwrap_or((None, None));
            let row = MapRow {
                name: is_changed(id, "name").then(|| name.clone()),
                model,
                icon,
            };
            if row != MapRow::default() {
                (self.map_rows).extend(rows.iter().map(|nth| (*nth, row.clone())));
            }
        }
        self
    }

    /// This catalogue with the planets that `other` has on the games' galaxy map.
    #[must_use]
    pub fn with_map_rows_of(mut self, other: &Self) -> Self {
        self.map_rows.clone_from(&other.map_rows);
        self
    }

    /// The name of a site as the player reads it. A site without a name of its
    /// own has the name of its body or its station.
    pub fn site_name(&self, site: &SiteDef) -> Option<&ShownText> {
        let own = &site.record.name;
        if *own == ShownText::default() {
            self.shown_name(site.of)
        } else {
            self.sites.get(&site.id).map(|site| &site.record.name)
        }
    }

    /// The look of the body that has the site. A station has none.
    pub fn look_of_site(&self, site: &SiteDef) -> Option<&LookDef> {
        self.look(self.bodies.get(&site.of)?.record.look.as_deref())
    }

    pub fn port(&self, id: InternId) -> Option<&PortDef> {
        self.ports.get(&id)
    }

    pub fn ports(&self) -> impl Iterator<Item = &PortDef> {
        self.ports.values()
    }

    /// The ports of a station.
    pub fn ports_of(&self, station: InternId) -> impl Iterator<Item = &PortDef> {
        (self.ports.values()).filter(move |port| InternId::of(&port.record.station) == station)
    }

    pub fn lanes(&self) -> impl Iterator<Item = &LaneDef> {
        self.lanes.values()
    }

    pub fn lane(&self, id: InternId) -> Option<&LaneDef> {
        self.lanes.get(&id)
    }

    /// The lanes that a ship can take from a system, each with the system where
    /// it ends.
    pub fn lanes_from(&self, system: InternId) -> impl Iterator<Item = (&LaneDef, InternId)> {
        self.lanes_from_system
            .get(&system)
            .into_iter()
            .flat_map(|lanes| lanes.iter())
            .filter_map(|&(lane, to)| Some((self.lanes.get(&lane)?, to)))
    }

    pub fn look(&self, name: Option<&str>) -> Option<&LookDef> {
        self.looks.get(&InternId::of(name?))
    }

    /// Every body, station and point of interest.
    pub fn places(&self) -> impl Iterator<Item = &Place> {
        self.places.values()
    }

    /// The body, the station or the point of interest with this number.
    pub fn place(&self, id: InternId) -> Option<&Place> {
        self.places.get(&id)
    }

    /// The name of a body, a station or a point of interest, as the player
    /// reads it.
    pub fn shown_name(&self, id: InternId) -> Option<&ShownText> {
        (self.bodies.get(&id).map(|def| &def.record.name))
            .or_else(|| self.stations.get(&id).map(|def| &def.record.name))
            .or_else(|| self.pois.get(&id).map(|def| &def.record.name))
            .or_else(|| self.systems.get(&id).map(|def| &def.record.name))
    }

    /// Where a place is at `galaxy_ms` from the middle of its system, in
    /// millimetres.
    pub fn place_mm(&self, id: InternId, galaxy_ms: u64) -> Option<[i64; 3]> {
        let mut at = self.places.get(&id)?;
        let mut sum = at.from_parent_mm(galaxy_ms);
        while let Some(parent) = at.parent.and_then(|parent| self.places.get(&parent)) {
            let step = parent.from_parent_mm(galaxy_ms);
            // The build checks that the sum of the whole way fits.
            sum = std::array::from_fn(|axis| sum[axis] + step[axis]);
            at = parent;
        }
        Some(sum)
    }

    /// How fast a place moves at `galaxy_ms` along the axes of its system, in
    /// metres per second.
    pub fn velocity(&self, id: InternId, galaxy_ms: u64) -> Option<[f64; 3]> {
        let mut at = self.places.get(&id)?;
        let mut sum = at.velocity(galaxy_ms);
        while let Some(parent) = at.parent.and_then(|parent| self.places.get(&parent)) {
            let step = parent.velocity(galaxy_ms);
            sum = std::array::from_fn(|axis| sum[axis] + step[axis]);
            at = parent;
        }
        Some(sum)
    }

    /// What a ship at `at_mm` in a system moves along with: the nearest body, station or
    /// point of interest whose space it is in. Far from everything there is nothing.
    pub fn moves_with(
        &self,
        system: InternId,
        at_mm: [i64; 3],
        galaxy_ms: u64,
    ) -> Option<InternId> {
        let system = self.systems.get(&system)?;
        (system.places.iter())
            .filter_map(|id| {
                let place = self.places.get(id)?;
                let of = self.place_mm(*id, galaxy_ms)?;
                let away = squared_mm(of, at_mm);
                let radius = i128::from(place.space_radius_mm);
                (away <= radius * radius).then_some((away, *id))
            })
            .min()
            .map(|(_, id)| id)
    }

    /// How far two systems are from each other, in light years.
    pub fn light_years(&self, from: InternId, to: InternId) -> Option<f64> {
        let (from, to) = (self.systems.get(&from)?, self.systems.get(&to)?);
        Some(light_years(from.record.galaxy_km, to.record.galaxy_km))
    }

    /// The rules for ships in a system: those of its galaxy, or the usual ones. A game
    /// without any has none.
    pub fn travel_in(&self, system: InternId) -> Option<&TravelDef> {
        let id = self.travel_of.get(&system)?;
        self.travels.get(id)
    }

    pub fn goods(&self) -> impl Iterator<Item = &GoodDef> {
        self.goods.values()
    }

    pub fn good(&self, id: InternId) -> Option<&GoodDef> {
        self.goods.get(&id)
    }

    pub fn markets(&self) -> impl Iterator<Item = &MarketDef> {
        self.markets.values()
    }

    /// What the body or the station `place` buys and sells.
    #[inline]
    pub fn market_at(&self, place: InternId) -> Option<&MarketDef> {
        self.market_of
            .get(&place)
            .map(|&idx| &self.markets.items[idx].1)
    }

    /// The economy of a place: that of its galaxy, or the usual one.
    #[inline]
    pub fn economy_at(&self, place: InternId) -> Option<&EconomyDef> {
        let id = self.places.get(&place)?.economy;
        if !id.is_some() {
            return None;
        }
        self.economies.get(&id)
    }

    /// Whether any economy in this catalog has mod changes.
    #[inline]
    pub(crate) fn has_economy_changes(&self) -> bool {
        self.any_economy_changes
    }

    /// The ships that fly on their own.
    pub fn traffic(&self) -> impl Iterator<Item = &TrafficDef> {
        self.traffic.values()
    }

    #[inline]
    pub fn traffic_of(&self, id: InternId) -> Option<&TrafficDef> {
        self.traffic.get(&id)
    }

    /// The way from `place` to where ships arrive there, with the length 1. At a planet it is
    /// the side of its star. A moon or a station is seen with what it goes around behind it.
    pub fn way_out(&self, place: InternId, galaxy_ms: u64) -> Option<DVec3> {
        let at = self.places.get(&place)?;
        let home = at.has_parent.then_some(()).and_then(|()| {
            let away: DVec3 = at.from_parent_mm(galaxy_ms).map(|part| part as f64);
            let length = dot(away, away).sqrt();
            let away = (length > 0.0).then(|| away.map(|part| part / length))?;
            Some(match at.kind {
                PlaceKind::Body(BodyKind::Planet) => away.map(|part| -part),
                _ => away,
            })
        });
        Some(home.unwrap_or([1.0, 0.0, 0.0]))
    }

    /// The body, the station or the point of interest that a ship goes to when its pilot chose
    /// `goal`. For a
    /// system it is its first planet, or its first star when it has none.
    pub fn arrival_at(&self, goal: InternId) -> Option<InternId> {
        if let Some(place) = self.places.get(&goal) {
            let is_rock = matches!(place.kind, PlaceKind::Body(BodyKind::Belt | BodyKind::Ring));
            return (!is_rock).then_some(goal);
        }
        let system = self.systems.get(&goal)?;
        let of_kind = |kind: BodyKind| {
            let mut places = system.places.iter();
            places.find(|id| self.places[*id].kind == PlaceKind::Body(kind))
        };
        (of_kind(BodyKind::Planet).or_else(|| of_kind(BodyKind::Star))).copied()
    }

    /// How far the surface of a body is from its middle, in millimetres. A station has
    /// none.
    #[inline]
    pub fn radius_mm(&self, place: InternId) -> i64 {
        self.bodies.get(&place).map_or(0, |body| body.radius_mm)
    }
}

/// The squared distance of two places in a system, exact.
fn squared_mm(a: [i64; 3], b: [i64; 3]) -> i128 {
    (0..3)
        .map(|axis| i128::from(a[axis]) - i128::from(b[axis]))
        .map(|away| away * away)
        .sum()
}

impl Place {
    /// Where it is at `galaxy_ms` from the middle of its parent, in
    /// millimetres.
    pub fn from_parent_mm(&self, galaxy_ms: u64) -> [i64; 3] {
        match &self.path {
            Path::Fixed(at) => *at,
            Path::Orbit(orbit) => orbit.at(galaxy_ms),
        }
    }

    fn velocity(&self, galaxy_ms: u64) -> [f64; 3] {
        match &self.path {
            Path::Fixed(_) => [0.0; 3],
            Path::Orbit(orbit) => orbit.velocity(galaxy_ms),
        }
    }

    /// How far it can be from the middle of its parent.
    fn furthest_mm(&self) -> f64 {
        match &self.path {
            Path::Fixed(at) => {
                let parts = at.map(|part| part as f64);
                parts.iter().map(|part| part * part).sum::<f64>().sqrt()
            }
            Path::Orbit(orbit) => orbit.radius_mm(),
        }
    }
}

fn body(id: InternId, name: &str, record: BodyRecord) -> Result<BodyDef, FieldError> {
    let radius_mm = distance(record.radius_km, "radius_km")?;
    let spin = (record.spin.as_ref())
        .map(|spin| Spin::new(spin, "spin"))
        .transpose()?;
    Ok(BodyDef {
        id,
        name: name.to_string(),
        record,
        radius_mm,
        spin,
    })
}

/// How many places for ships an area has at most.
const MOST_LANDINGS: usize = 256;

/// How weak and how strong the gravity of an area can be. 1 is that of the KOTOR games. Who jumps
/// without any gravity would never come down again.
const AREA_GRAVITY: [f32; 2] = [0.1, 3.0];

/// How far from the middle of an area a ship can land, in metres.
const FARTHEST_LANDING_M: f32 = 100_000.0;

fn site(id: InternId, name: &str, record: SiteRecord) -> Result<SiteDef, FieldError> {
    if record.module.is_empty() {
        return Err(FieldError::new("module", "a site names an area"));
    }
    let map = record.kind == SiteKind::Map;
    let most = if map { MOST_MAP_NAME } else { MOST_FILE_NAME };
    if record.module.len() > most {
        let what = if map { "a map" } else { "a module" };
        let says = format!("the name of {what} has at most {most} letters");
        return Err(FieldError::new("module", says));
    }
    if let Some(copy) = &record.copy {
        let is_plain = |letter: char| letter.is_ascii_alphanumeric() || letter == '_';
        if !(1..=MOST_COPY_NAME).contains(&copy.len()) || !copy.chars().all(is_plain) {
            let says = format!(
                "the name of a copy has 1 to {MOST_COPY_NAME} letters, digits and underscores"
            );
            return Err(FieldError::new("copy", says));
        }
    }
    if record.transition == TransitionKind::Seamless {
        return Err(FieldError::new(
            "transition",
            "no version of kjk can fly down to a planet without a break yet. Use `loading` or `masked`",
        ));
    }
    if record.transition == TransitionKind::Masked && record.least_ms == 0 {
        return Err(FieldError::new(
            "least_ms",
            "a `masked` way needs the time that it takes at least, such as 8000",
        ));
    }
    if record.landings.len() > MOST_LANDINGS {
        return Err(FieldError::new(
            "landings",
            format!("an area has at most {MOST_LANDINGS} places for ships"),
        ));
    }
    for (nth, landing) in record.landings.iter().enumerate() {
        let is_inside = |metres: &f32| metres.is_finite() && metres.abs() <= FARTHEST_LANDING_M;
        if !landing.at.iter().all(is_inside) || !landing.facing_deg.is_finite() {
            return Err(FieldError::new(
                format!("landings[{nth}].at"),
                format!("a ship lands at most {FARTHEST_LANDING_M} m from the middle of the area"),
            ));
        }
    }
    let [least, most] = AREA_GRAVITY;
    if !(least..=most).contains(&record.gravity) {
        return Err(FieldError::new(
            "gravity",
            format!("the gravity is between {least} and {most}. 1 is that of the KOTOR games"),
        ));
    }
    if let Some(entry) = &record.galaxy_map {
        if !entry.at.iter().all(|part| (0.0..=1.0).contains(part)) {
            return Err(FieldError::new(
                "galaxy_map.at",
                "the place on the map is two numbers from 0 to 1",
            ));
        }
        let script = entry.script.iter().map(|script| ("script", script));
        let movies = entry.movies.iter().map(|movie| ("movies", movie));
        for (field, file) in script.chain(movies) {
            if !(1..=MOST_FILE_NAME).contains(&file.len()) {
                return Err(FieldError::new(
                    format!("galaxy_map.{field}"),
                    format!(
                        "`{file}` is no name of a file of the game, which has 1 to {MOST_FILE_NAME} letters"
                    ),
                ));
            }
        }
        if entry.script.is_some() && !entry.movies.is_empty() {
            return Err(FieldError::new(
                "galaxy_map.movies",
                "a site with a script has no movies of its own, because the script plays them",
            ));
        }
    }
    let area = match &record.copy {
        Some(copy) => sim_core::campaign::copy_of_area(&record.module, copy),
        None => record.module.clone(),
    };
    Ok(SiteDef {
        id,
        name: name.to_string(),
        area,
        record,
        of: InternId::NONE,
    })
}

fn look(id: InternId, name: &str, record: LookRecord) -> Result<LookDef, FieldError> {
    let colors = [
        ("color", record.color),
        ("second_color", record.second_color),
        ("air_color", record.air_color),
        ("haze_color", record.haze_color),
    ];
    for (field, color) in colors {
        if !color.iter().all(|part| (0.0..=1.0).contains(part)) {
            return Err(FieldError::new(
                field,
                "red, green and blue are each from 0 to 1",
            ));
        }
    }
    if record.light < 0.0 || record.air_km < 0.0 {
        let field = if record.light < 0.0 {
            "light"
        } else {
            "air_km"
        };
        return Err(FieldError::new(field, "expected at least 0"));
    }
    if record.stars > MOST_STARS {
        return Err(FieldError::new("stars", "a sky has at most 20,000 stars"));
    }
    Ok(LookDef {
        id,
        name: name.to_string(),
        record,
    })
}
