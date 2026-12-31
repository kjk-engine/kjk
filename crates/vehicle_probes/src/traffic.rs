//! Checks of the ships that fly between star systems while no player is near.
//!
//! A mod adds two star systems, four stations and 200 traders. The fifth station and the
//! third star system are those that come with kjk. Nobody makes or uses up the ore of the
//! mod, so its amount shows whether a trader ever loses or doubles something.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::time::Instant;

use record::{ContentRecords, parse_record_toml};
use sim::action::Goal;
use sim::probe::{Checks, check};
use sim::{Command, TickInput, UniverseRecording};
use sim_core::quat::{DVec3, dot};
use sim_core::wire::{ByteReader, Writer};
use sim_core::{CraftPos, InternId, SimId, UniverseId};
use sim_world::craft::{Cargo, Choice, CraftPilot};
use sim_world::engine::{EngineBuilder, EngineError};
use space_api::{
    Fleet, GeneratedGalaxies, HOUR_MS, Skies, SpacePlugins, Stay, Traffic, TrafficEvent,
    TrafficStep, UniverseCatalog, Whereabouts,
};
use vehicle_api::VehicleCatalog;

use crate::travel::{PILOT, Trip, level_for};
use crate::{TICKS_A_SECOND, ahead, checked};

const SEED: u64 = 77;

pub(crate) const HALVANE: &str = "kjk.space:system/halvane";
const ORE: &str = "probe.trade:good/ore";
const FOOD: &str = "probe.trade:good/food";
const TRADERS: u32 = 200;

/// The groups of `traffic` that the mod of a check brings. kjk has traders of its own in Halvane.
fn of_mod(traffic: &Traffic) -> impl Iterator<Item = &Fleet> {
    let own = id("kjk.space:traffic/halvane_traders");
    let fleets = traffic.fleets().map(|(_, fleet)| fleet);
    fleets.filter(move |fleet| fleet.of != own)
}

/// Where the traders fly.
pub(crate) const PORTS: [&str; 5] = [
    "kjk.space:station/halvane_waystation",
    "probe.trade:station/ammar_ring",
    "probe.trade:station/orrin_high",
    "probe.trade:station/orrin_yard",
    "probe.trade:station/veld_gate",
];

pub(crate) const TRADE: &str = r#"
schema = 1

[[records]]
record = "probe.trade:system/orrin"
[records.fields]
name = "Orrin"
galaxy_km = [212_600_000_000_000_000, -84_000_000_000_000_000, 1_100_000_000_000_000]
stars = ["probe.trade:body/orrin_sun"]

[[records]]
record = "probe.trade:body/orrin_sun"
[records.fields]
name = "Orrin's Sun"
kind = "star"
radius_km = 500_000
space_radius_km = 7_000_000

[[records]]
record = "probe.trade:body/orrin_one"
[records.fields]
name = "Orrin I"
kind = "planet"
parent = "probe.trade:body/orrin_sun"
radius_km = 5_000
space_radius_km = 50_000
orbit = { radius_km = 90_000_000, period_days = 200, phase_deg = 40 }

[[records]]
record = "probe.trade:system/veld"
[records.fields]
name = "Veld"
galaxy_km = [212_000_000_000_000_000, -85_200_000_000_000_000, 1_100_000_000_000_000]
stars = ["probe.trade:body/veld_sun"]

[[records]]
record = "probe.trade:body/veld_sun"
[records.fields]
name = "Veld's Sun"
kind = "star"
radius_km = 700_000
space_radius_km = 9_000_000

[[records]]
record = "probe.trade:station/ammar_ring"
[records.fields]
name = "Ammar Ring"
parent = "kjk.space:body/grand_ammar"
vehicle = "kjk.vehicles:vehicle/waystation"
orbit = { radius_km = 200_000, period_days = 1.1, phase_deg = 10 }

[[records]]
record = "probe.trade:station/orrin_high"
[records.fields]
name = "Orrin High"
parent = "probe.trade:body/orrin_one"
vehicle = "kjk.vehicles:vehicle/waystation"
orbit = { radius_km = 16_000, period_days = 0.2 }

[[records]]
record = "probe.trade:station/orrin_yard"
[records.fields]
name = "Orrin Yard"
parent = "probe.trade:body/orrin_one"
vehicle = "kjk.vehicles:vehicle/waystation"
orbit = { radius_km = 30_000, period_days = 0.6, phase_deg = 150 }

[[records]]
record = "probe.trade:station/veld_gate"
[records.fields]
name = "Veld Gate"
parent = "probe.trade:body/veld_sun"
vehicle = "kjk.vehicles:vehicle/waystation"
orbit = { radius_km = 120_000_000, period_days = 300 }

[[records]]
record = "probe.trade:good/ore"
[records.fields]
name = "Ore"
price = 40

[[records]]
record = "probe.trade:good/food"
[records.fields]
name = "Food"
price = 25

[[records]]
record = "probe.trade:market/halvane"
[records.fields]
at = "kjk.space:station/halvane_waystation"
goods.ore = { good = "probe.trade:good/ore", stock = 9_000, most = 10_000 }
goods.food = { good = "probe.trade:good/food", stock = 500, most = 4_000, per_hour = -900 }

[[records]]
record = "probe.trade:market/ammar"
[records.fields]
at = "probe.trade:station/ammar_ring"
goods.ore = { good = "probe.trade:good/ore", stock = 0, most = 10_000 }
goods.food = { good = "probe.trade:good/food", stock = 500, most = 4_000, per_hour = -600 }

[[records]]
record = "probe.trade:market/orrin_high"
[records.fields]
at = "probe.trade:station/orrin_high"
goods.ore = { good = "probe.trade:good/ore", stock = 200, most = 10_000 }
goods.food = { good = "probe.trade:good/food", stock = 3_000, most = 4_000, per_hour = 2_500 }

[[records]]
record = "probe.trade:market/orrin_yard"
[records.fields]
at = "probe.trade:station/orrin_yard"
goods.ore = { good = "probe.trade:good/ore", stock = 0, most = 10_000 }
goods.food = { good = "probe.trade:good/food", stock = 100, most = 4_000, per_hour = -500 }

[[records]]
record = "probe.trade:market/veld"
[records.fields]
at = "probe.trade:station/veld_gate"
goods.ore = { good = "probe.trade:good/ore", stock = 1_000, most = 10_000 }
goods.food = { good = "probe.trade:good/food", stock = 0, most = 4_000, per_hour = -500 }

[[records]]
record = "probe.trade:traffic/traders"
[records.fields]
name = "Trader"
fleets = 200
ship = "kjk.vehicles:vehicle/courier"
hold = 30
places = [
    "kjk.space:station/halvane_waystation",
    "probe.trade:station/ammar_ring",
    "probe.trade:station/orrin_high",
    "probe.trade:station/orrin_yard",
    "probe.trade:station/veld_gate",
]
"#;

/// The factions of the raiders and of everybody else.
pub(crate) const RAIDERS: u8 = 1;
pub(crate) const OTHERS: u8 = 5;

/// Raiders who wait at each station, and a patrol against them.
const WAR: &str = r#"
[[records]]
record = "probe.trade:traffic/raiders"
[records.fields]
name = "Raiders"
does = "raid"
fleets = 10
count = 2
ship = "kjk.vehicles:vehicle/courier"
pilot = "kjk.vehicles:pilot/raider"
faction = 1
hold = 30
stay_s = 1_800
again_s = 1_800
places = [
    "kjk.space:station/halvane_waystation",
    "probe.trade:station/ammar_ring",
    "probe.trade:station/orrin_high",
    "probe.trade:station/orrin_yard",
    "probe.trade:station/veld_gate",
]

[[records]]
record = "probe.trade:traffic/patrol"
[records.fields]
name = "Patrol"
does = "patrol"
fleets = 5
count = 2
ship = "kjk.vehicles:vehicle/courier"
pilot = "kjk.vehicles:pilot/patrol"
stay_s = 900
places = [
    "kjk.space:station/halvane_waystation",
    "probe.trade:station/ammar_ring",
    "probe.trade:station/orrin_high",
    "probe.trade:station/orrin_yard",
    "probe.trade:station/veld_gate",
]
"#;

/// The records of a galaxy with traders, raiders and patrols.
fn at_war() -> String {
    let trader = "hold = 30\npilot = \"kjk.vehicles:pilot/trader\"\n";
    TRADE.replacen("hold = 30\n", trader, 1) + WAR
}

/// Raiders attack everybody, and everybody attacks them.
pub(crate) fn attacks(a: u8, b: u8) -> bool {
    (a == RAIDERS) != (b == RAIDERS)
}

pub(crate) fn skies<'a>(
    vehicles: &'a VehicleCatalog,
    catalog: &'a Arc<UniverseCatalog>,
) -> Skies<'a> {
    Skies {
        catalog,
        vehicles,
        at_war: &attacks,
        seed: SEED,
        fights: sim::fight_rules(&rules::RuleBook::defaults()),
    }
}

pub(crate) fn id(name: &str) -> InternId {
    InternId::of(name)
}

/// The vehicles and the star systems of kjk together with those of the mod `text`.
pub(crate) fn catalogs(
    text: &str,
) -> Result<(vehicle_api::VehicleCatalog, UniverseCatalog), String> {
    catalogs_with(text, |_| Ok(()))
}

/// The same with what `add` puts into the engine. A mod with an empty `text` has no records.
pub(crate) fn catalogs_with(
    text: &str,
    add: impl Fn(&mut EngineBuilder) -> Result<(), EngineError>,
) -> Result<(vehicle_api::VehicleCatalog, UniverseCatalog), String> {
    let mut records: ContentRecords = vehicle_builtin::records()?;
    records.add(space_builtin::records()?)?;
    let own = match text {
        "" => Vec::new(),
        text => parse_record_toml(text, "trade.rec.toml")?,
    };
    let records = records.with(&[("probe.trade".to_string(), own)])?;
    let vehicles = checked(&records)?;
    let mut engine = EngineBuilder::new();
    space_builtin::register(&mut engine).map_err(|error| error.to_string())?;
    add(&mut engine).map_err(|error| error.to_string())?;
    let plugins = SpacePlugins::of(&engine.build());
    let kept = GeneratedGalaxies::default();
    let universe = space_builtin::catalog(&records, &vehicles, &plugins, &kept)
        .map_err(|problems| record::list_problems(&problems))?;
    Ok((vehicles, universe))
}

/// A galaxy whose ships fly, without any cells and players.
#[derive(Clone)]
pub(crate) struct Galaxy {
    vehicles: Arc<VehicleCatalog>,
    catalog: Arc<UniverseCatalog>,
    traffic: Traffic,
    next: u64,
    pub told: Vec<TrafficEvent>,
}

impl Galaxy {
    /// Nobody was anywhere yet.
    fn unseen(text: &str) -> Result<Self, String> {
        let (vehicles, catalog) = catalogs(text)?;
        Ok(Self::over(Arc::new(vehicles), Arc::new(catalog)))
    }

    /// The same with these star systems.
    pub fn over(vehicles: Arc<VehicleCatalog>, catalog: Arc<UniverseCatalog>) -> Self {
        Self {
            vehicles,
            catalog,
            traffic: Traffic::default(),
            next: 1,
            told: Vec::new(),
        }
    }

    /// A player comes into the first star system at the start.
    fn of(text: &str) -> Result<Self, String> {
        let mut all = Self::unseen(text)?;
        all.touch(HALVANE, 0);
        Ok(all)
    }

    pub fn touch(&mut self, system: &str, now_ms: u64) {
        let skies = skies(&self.vehicles, &self.catalog);
        let next = &mut self.next;
        self.traffic.touch(skies, id(system), now_ms, &mut || {
            *next += 1;
            Some(UniverseId(*next))
        });
    }

    pub fn to(&mut self, to_ms: u64) {
        let skies = skies(&self.vehicles, &self.catalog);
        self.told.extend(self.traffic.catch_up_to(skies, to_ms));
    }

    /// How many units of a good there are in all markets and ships together.
    fn whole(&self, good: &str) -> f64 {
        let markets: f64 = (self.catalog.markets())
            .flat_map(|market| self.traffic.shelves(&self.catalog, market.at))
            .filter(|shelf| shelf.good == id(good))
            .map(|shelf| shelf.stock)
            .sum();
        let ships: u32 = (self.traffic.fleets())
            .filter_map(|(_, fleet)| fleet.cargo)
            .filter(|(carried, _)| *carried == id(good))
            .map(|(_, units)| units)
            .sum();
        markets + f64::from(ships)
    }

    fn stock(&self, place: &str, good: &str) -> f64 {
        self.stock_of(id(place), id(good))
    }

    pub fn stock_of(&self, place: InternId, good: InternId) -> f64 {
        (self.traffic.shelves(&self.catalog, place).iter())
            .find(|shelf| shelf.good == good)
            .map_or(0.0, |shelf| shelf.stock)
    }

    fn bytes(&self) -> Vec<u8> {
        let mut out = Writer::default();
        self.traffic.encode(&mut out);
        out.0
    }
}

/// 200 traders carry goods between five stations in three star systems, and nobody is there
/// to see it.
fn trades() -> Result<String, String> {
    let mut galaxy = Galaxy::of(TRADE)?;
    let (ore, fleets) = (galaxy.whole(ORE), of_mod(&galaxy.traffic).count());
    let empty = galaxy.stock(PORTS[1], ORE);
    for second in 1..=12 * 3_600_u64 {
        galaxy.to(second * 1_000);
    }
    let mut sold = 0_u64;
    let mut trips = 0;
    let mut seen = BTreeSet::new();
    let ports = PORTS.map(id);
    for event in &galaxy.told {
        match event.what {
            TrafficStep::Traded {
                at,
                units,
                sold: true,
                ..
            } if ports.contains(&at) => {
                sold += u64::from(units);
                seen.insert(at);
            }
            TrafficStep::Arrived(at) if ports.contains(&at) => trips += 1,
            _ => {}
        }
    }
    let after = galaxy.whole(ORE);
    let brought = galaxy.stock(PORTS[1], ORE);
    let poorest = (of_mod(&galaxy.traffic).map(|fleet| fleet.credits)).min();
    let mean: i64 = of_mod(&galaxy.traffic)
        .map(|fleet| fleet.credits)
        .sum::<i64>()
        / i64::from(TRADERS);
    let has_food = PORTS.map(|place| galaxy.stock(place, FOOD).round());
    check(
        fleets == TRADERS as usize
            && (after - ore).abs() < 0.001
            && brought > empty + 100.0
            && seen.len() == PORTS.len()
            && poorest.is_some_and(|credits| credits >= 0),
        format!(
            "in 12 hours {fleets} traders arrived {trips} times and sold {sold} units at {} stations. There were {ore} units of ore before and {after} after it, and the ring has {brought:.0} of them instead of {empty:.0}. A trader has {mean} credits on average, and the poorest one {}. The stations have {has_food:?} units of food",
            seen.len(),
            poorest.unwrap_or(0),
        ),
    )
}

/// It does not matter how often somebody asks for the traffic, also when there is war.
fn any_step() -> Result<String, String> {
    let start = Galaxy::of(&at_war())?;
    let end = 50 * 60_000;
    let run = |step: u64| {
        let mut galaxy = start.clone();
        let mut at = 0;
        while at < end {
            at = (at + step).min(end);
            galaxy.to(at);
        }
        galaxy
    };
    let (ticks, seconds, whole) = (run(8), run(1_000), run(end));
    let fights = (whole.told.iter()).filter(|event| matches!(event.what, TrafficStep::Attacked(_)));
    let fights = fights.count();
    check(
        fights > 0
            && ticks.told == seconds.told
            && ticks.told == whole.told
            && ticks.traffic == seconds.traffic
            && ticks.traffic == whole.traffic
            && !whole.told.is_empty(),
        format!(
            "50 minutes in steps of 8 ms, of a second and in one step had {}, {} and {} events with {fights} fights, and the same end",
            ticks.told.len(),
            seconds.told.len(),
            whole.told.len()
        ),
    )
}

/// A game that is loaded in the middle of a fight goes on in the same way.
fn loads() -> Result<String, String> {
    let mut galaxy = Galaxy::of(&at_war())?;
    galaxy.to(40 * 60_000);
    // A fight that began a while ago and is not over yet.
    let mut at = 40 * 60_000;
    let is_on = |galaxy: &Galaxy, at: u64| {
        (galaxy.traffic.fights())
            .any(|(_, fight)| fight.began_ms + 20_000 < at && at + 5_000 < fight.until_ms())
    };
    while !is_on(&galaxy, at) && at < 80 * 60_000 {
        at += 1_000;
        galaxy.to(at);
    }
    let fights = galaxy.traffic.fights().count();
    let bytes = galaxy.bytes();
    let read = Traffic::decode(&mut ByteReader::new("traffic", &bytes))
        .map_err(|error| error.to_string())?;
    let is_same = read == galaxy.traffic;
    galaxy.told.clear();
    let mut other = galaxy.clone();
    other.traffic = read;
    galaxy.to(90 * 60_000);
    other.to(90 * 60_000);
    check(
        is_same && fights > 0 && galaxy.told == other.told && galaxy.bytes() == other.bytes(),
        format!(
            "{} bytes hold everything with {fights} fights, and {} events after that are the same",
            bytes.len(),
            other.told.len()
        ),
    )
}

fn speed(vel: DVec3) -> f64 {
    dot(vel, vel).sqrt()
}

/// The ships of a trip never jump from one place to another except between the stars.
fn flies() -> Result<String, String> {
    let mut galaxy = Galaxy::of(TRADE)?;
    let (vehicles, catalog) = (Arc::clone(&galaxy.vehicles), Arc::clone(&galaxy.catalog));
    let skies = skies(&vehicles, &catalog);
    galaxy.to(1_000);
    let mut said = String::new();
    let mut whole = 0;
    let (mut worst, mut near, mut far, mut jumps) = (0.0_f64, 0, 0, 0);
    let on_way: Vec<UniverseId> = (galaxy.traffic.fleets())
        .filter(|(_, fleet)| matches!(fleet.stay, Stay::Way { .. }))
        .map(|(id, _)| id)
        .collect();
    let mut pairs = BTreeSet::new();
    for fleet in on_way {
        let Some(trip) = galaxy.traffic.trip(skies, fleet) else {
            return Err("a fleet on its way has no trip".to_string());
        };
        let Some(Stay::Way { from, to, .. }) = galaxy.traffic.fleet(fleet).map(|fleet| fleet.stay)
        else {
            continue;
        };
        if !pairs.insert((from, to)) {
            continue;
        }
        whole += 1;
        let system = catalog.place(from).map(|at| at.system);
        let is_jump = system != catalog.place(to).map(|at| at.system);
        jumps += usize::from(is_jump);
        // The place in the star system and the speed after each 100 ms.
        let mut last: Option<([i64; 3], f64, u8)> = None;
        let mut at = 0;
        while at <= trip.whole_ms() {
            let place = trip.at(&catalog, at, at, 5).ok_or("a trip has no place")?;
            let now = match place {
                Whereabouts::Near {
                    place, from_m, vel, ..
                } => {
                    near += 1;
                    let own = catalog.place_mm(place, at).ok_or("a place is gone")?;
                    let at_mm = std::array::from_fn(|axis| {
                        own[axis] + (from_m[axis] * 1_000.0).round() as i64
                    });
                    Some((at_mm, speed(vel), 0))
                }
                Whereabouts::Far { at_mm, vel, .. } => {
                    far += 1;
                    Some((at_mm, speed(vel), 1))
                }
                Whereabouts::Jumping => None,
            };
            if let (Some((before, slow, kind)), Some((after, fast, now))) = (last, now) {
                let way: f64 = (0..3)
                    .map(|axis| (after[axis] - before[axis]) as f64 / 1_000.0)
                    .map(|part| part * part)
                    .sum::<f64>()
                    .sqrt();
                // Stations go around their planet with up to 20 km/s.
                let most = (slow.max(fast) + 60_000.0) * 0.1 + 1_000.0;
                if kind == now || way > most {
                    worst = worst.max(way / most);
                }
            }
            last = now;
            at += 100;
        }
        let _ = write!(said, " {:.0}", trip.whole_ms() as f64 / 1_000.0);
    }
    check(
        worst <= 1.0 && whole >= 15 && jumps >= 8 && near > 0 && far > 0,
        format!(
            "{whole} ways between the stations take{said} s, {jumps} of them with a jump. No ship was ever farther than {:.0}% of what its speed allows from where it was 100 ms before",
            worst * 100.0
        ),
    )
}

/// The game was away for 30 days.
fn long_gap() -> Result<String, String> {
    let new = Galaxy::of(TRADE)?;
    let days = 30 * 24 * HOUR_MS;
    let mut galaxy = new.clone();
    let ore = galaxy.whole(ORE);
    let start = Instant::now();
    galaxy.to(days);
    let took = start.elapsed().as_secs_f64();
    let ore_after = galaxy.whole(ORE);
    let mut exact = new;
    let start = Instant::now();
    let mut at = 0;
    while at < days {
        at += 50 * 60_000;
        exact.to(at.min(days));
    }
    let exactly = start.elapsed().as_secs_f64();
    let stocks = |galaxy: &Galaxy, good: &str| PORTS.map(|place| galaxy.stock(place, good));
    let mut apart = 0.0_f64;
    for good in [ORE, FOOD] {
        for (a, b) in (stocks(&galaxy, good).iter()).zip(stocks(&exact, good)) {
            apart = apart.max((a - b).abs());
        }
    }
    check(
        (ore_after - ore).abs() < 0.001 && took < 5.0,
        format!(
            "30 days took {took:.2} s with {} events, and {exactly:.2} s with {} events without the long steps. {ore_after} of {ore} units of ore are there. No stock differs by more than {apart:.0} units",
            galaxy.told.len(),
            exact.told.len()
        ),
    )
}

/// The record of the patrols, which is the last one of [`WAR`].
const PATROL: &str = "\n[[records]]\nrecord = \"probe.trade:traffic/patrol\"";

/// A courier that is out of action after the first hit.
const WEAK: &str = r#"
[[records]]
record = "kjk.vehicles:vehicle/courier"
[records.fields]
hull_points = 1
"#;

/// A game is saved while a patrol is on its way to a fight. It goes on with other records, in which
/// there is no patrol or in which the fight is over before the patrol comes.
fn changed_fight() -> Result<String, String> {
    let text = at_war();
    let mut galaxy = Galaxy::of(&text)?;
    let called = |galaxy: &Galaxy| {
        (galaxy.traffic.fights()).find_map(|(key, fight)| {
            let helper = galaxy.traffic.fleet(fight.helper?.fleet)?;
            (helper.of == id(WORKS[1])).then_some((key, *fight))
        })
    };
    let mut at = 0;
    let (key, fight) = loop {
        if let Some(found) = called(&galaxy) {
            break found;
        }
        if at > 12 * HOUR_MS {
            return Err("no patrol came to help in 12 hours".into());
        }
        at += 1_000;
        galaxy.to(at);
    };
    let bytes = galaxy.bytes();
    let (without, _) = text.split_once(PATROL).ok_or("there is no patrol")?;
    let mut wrong = Vec::new();
    for (what, text) in [
        ("the same records", text.clone()),
        ("records without a patrol", without.to_string()),
        ("records with a weak hull", text.clone() + WEAK),
    ] {
        let mut other = Galaxy::unseen(&text)?;
        other.traffic = Traffic::decode(&mut ByteReader::new("traffic", &bytes))
            .map_err(|error| error.to_string())?;
        let end = fight.until_ms() + 60_000;
        let ran = catch_unwind(AssertUnwindSafe(|| other.to(end)));
        let mut fights = other.traffic.fights();
        if ran.is_err() {
            wrong.push(format!("the game stopped with {what}"));
        } else if fights.any(|(own, now)| own == key && now.began_ms == fight.began_ms) {
            wrong.push(format!("the fight never ended with {what}"));
        }
    }
    check(
        wrong.is_empty(),
        match wrong.is_empty() {
            true => format!(
                "a patrol was called after {} s of a fight of {} s. The fight ended with the same records, without the record of the patrol and with couriers of 1 hull point",
                (at - fight.began_ms) / 1_000,
                fight.seconds
            ),
            false => wrong.join(", "),
        },
    )
}

/// A pilot who throws the cargo away after the first hit on the hull. A second later the pilot
/// surrenders when the ship is too slow to flee.
const MEEK: &str = r#"
[[records]]
record = "probe.trade:pilot/meek"
[records.fields]
model = "fighter"
flee_hull_share = 1.0
yield_hull_share = 1.0
drops_cargo = "yes"
"#;

/// Two slow traders fly together. A ship that surrenders throws its own part of the cargo away,
/// and the other ship keeps its part or throws all of it away later.
fn keeps_other_part() -> Result<String, String> {
    let one = "fleets = 200\nship = \"kjk.vehicles:vehicle/courier\"\n";
    let two = "fleets = 200\ncount = 2\nship = \"kjk.vehicles:vehicle/freighter\"\n";
    let pairs = at_war().replacen(one, two, 1);
    let pairs = pairs.replacen("kjk.vehicles:pilot/trader", "probe.trade:pilot/meek", 1) + MEEK;
    let mut galaxy = Galaxy::of(&pairs)?;
    let cargo = |galaxy: &Galaxy| -> BTreeMap<UniverseId, u32> {
        let fleets = galaxy.traffic.fleets();
        let loads = fleets.filter_map(|(id, fleet)| Some((id, fleet.cargo?.1)));
        loads.collect()
    };
    let (mut cases, mut wrong) = (0, Vec::new());
    for second in 1..=12 * 3_600_u64 {
        let before = cargo(&galaxy);
        galaxy.told.clear();
        galaxy.to(second * 1_000);
        let mut of: BTreeMap<UniverseId, Vec<TrafficStep>> = BTreeMap::new();
        for event in &galaxy.told {
            of.entry(event.fleet).or_default().push(event.what);
        }
        for (fleet, steps) in of {
            // One ship or both surrendered, and nothing else happened to the group in this
            // second.
            let thrown = match steps[..] {
                [
                    TrafficStep::Dropped { units, .. },
                    TrafficStep::Surrendered,
                    TrafficStep::Lost(1),
                ] => units,
                [
                    TrafficStep::Dropped { units, .. },
                    TrafficStep::Surrendered,
                    TrafficStep::Lost(1),
                    TrafficStep::Dropped { units: other, .. },
                    TrafficStep::Surrendered,
                    TrafficStep::Lost(0),
                ] => units + other,
                _ => continue,
            };
            let had = before.get(&fleet).copied().unwrap_or(0);
            let has = cargo(&galaxy).get(&fleet).copied().unwrap_or(0);
            cases += 1;
            if has + thrown != had {
                wrong.push(format!(
                    "{has} of {had} units after {thrown} were thrown away"
                ));
            }
        }
    }
    check(
        cases > 0 && wrong.is_empty(),
        format!(
            "in 12 hours ships of {cases} groups of two traders surrendered. {} of these groups lost more cargo than their ships threw away: {}",
            wrong.len(),
            wrong.first().map_or("none", String::as_str)
        ),
    )
}

/// Two traders fly together, and both throw their parts away. The parts are equal, and nothing is
/// lost. One that is already empty has nothing left to throw away or to lose, also after a load.
fn equal_parts() -> Result<String, String> {
    let pairs = TRADE.replacen("fleets = 200\n", "fleets = 200\ncount = 2\n", 1);
    let mut galaxy = Galaxy::of(&pairs)?;
    galaxy.to(60 * 60_000);
    let (vehicles, catalog) = (galaxy.vehicles.clone(), galaxy.catalog.clone());
    let skies = skies(&vehicles, &catalog);
    let mut loaded = galaxy.traffic.fleets().filter_map(|(id, fleet)| {
        let units = fleet.cargo?.1;
        (fleet.ships.len() == 2 && units >= 4).then_some((id, units))
    });
    let (fleet, had) = loaded.next().ok_or("no pair has goods")?;
    drop(loaded);
    let units = |part: Option<(InternId, u32)>| part.map_or(0, |(_, units)| units);
    let mut both = galaxy.traffic.clone();
    let parts = [0, 1].map(|nth| units(both.drop_cargo(fleet, nth)));
    galaxy.traffic.drop_cargo(fleet, 0);
    let bytes = galaxy.bytes();
    let mut one = Traffic::decode(&mut ByteReader::new("traffic", &bytes))
        .map_err(|error| error.to_string())?;
    let is_same = one == galaxy.traffic;
    let again = units(one.drop_cargo(fleet, 0));
    one.lose(skies, fleet, 0);
    let left = units(one.fleet(fleet).and_then(|own| own.cargo));
    check(
        parts == [had.div_ceil(2), had / 2] && is_same && again == 0 && left == had / 2,
        format!(
            "of {had} units the ships threw {parts:?} away. The first ship had {again} when it was asked again, and when it was lost the other one still had {left}. The same after a load: {is_same}"
        ),
    )
}

/// Changes the pilots of `ships`, which fly near a player.
fn change_pilots(trip: &mut Trip, ships: &[SimId], change: impl Fn(&mut CraftPilot)) {
    for ship in ships {
        let cell = trip.drive.universe.entity_cell(*ship);
        if let Some(cell) = cell.and_then(|cell| trip.drive.universe.cell_mut(cell)) {
            cell.sim_mut().change_craft(*ship, |craft| {
                if let Some(pilot) = &mut craft.pilot {
                    change(pilot);
                }
            });
        }
    }
}

/// Two traders fly near a player. One of them throws its goods away and flies on, and it stays
/// empty. When two surrender at the same time, they throw everything away together.
fn empty_ships() -> Result<String, String> {
    let pairs = TRADE.replacen("fleets = 200\n", "fleets = 200\ncount = 2\n", 1);
    let near = || -> Result<(Trip, UniverseId, Vec<SimId>, u32), String> {
        let mut trip = Trip::in_traffic(catalogs(&pairs)?, PORTS[0], [3_000.0, 2_000.0, 500.0])?;
        for _ in 0..120 {
            watch(&mut trip, 1.0, &mut Watched::default())?;
            for (fleet, ships) in real(&trip) {
                let own = trip.drive.universe.traffic().fleet(fleet);
                let units = own.and_then(|own| own.cargo).map_or(0, |(_, units)| units);
                if ships.len() == 2 && units >= 4 {
                    return Ok((trip, fleet, ships, units));
                }
            }
        }
        Err("no pair with goods came".to_string())
    };
    // The units that the group threw away in the next two seconds. The game looks at the ships
    // of a group once in every second.
    let dropped = |trip: &mut Trip, fleet: UniverseId| -> Result<Vec<u32>, String> {
        let mut input = TickInput::default();
        input.insert(PILOT, Command::default());
        let mut all = Vec::new();
        for _ in 0..2 * TICKS_A_SECOND {
            trip.tick(&input)?;
            let events = trip.drive.universe.last_traffic().iter();
            all.extend(
                events
                    .filter(|event| event.fleet == fleet)
                    .filter_map(|event| match event.what {
                        TrafficStep::Dropped { units, .. } => Some(units),
                        _ => None,
                    }),
            );
        }
        Ok(all)
    };
    let throws = |pilot: &mut CraftPilot| pilot.cargo = Cargo::Dropped;
    let (mut trip, fleet, ships, had) = near()?;
    change_pilots(&mut trip, &ships[..1], throws);
    let first = dropped(&mut trip, fleet)?;
    let has = [ships[0], ships[1]].map(|ship| {
        let craft = trip.drive.universe.craft(ship);
        craft.and_then(|craft| craft.pilot).map(|pilot| pilot.cargo)
    });
    change_pilots(&mut trip, &ships[..1], throws);
    let again = dropped(&mut trip, fleet)?;
    let left = (trip.drive.universe.traffic().fleet(fleet)).and_then(|own| own.cargo);
    let left = left.map_or(0, |(_, units)| units);

    let (mut trip, fleet, ships, both_had) = near()?;
    change_pilots(&mut trip, &ships, |pilot| {
        (pilot.choice, pilot.cargo) = (Choice::Surrender, Cargo::Dropped);
    });
    let both = dropped(&mut trip, fleet)?;
    check(
        first == [had.div_ceil(2)]
            && has == [Some(Cargo::None), Some(Cargo::Own)]
            && again.is_empty()
            && left == had / 2
            && both == [both_had.div_ceil(2), both_had / 2],
        format!(
            "a ship threw {first:?} of {had} units away. After two seconds the two ships had {has:?}. The empty one threw {again:?} away the second time, and the group kept {left}. Two ships that surrendered at the same time threw {both:?} of {both_had} away"
        ),
    )
}

/// What happened in the fights of a galaxy.
#[derive(Debug, Default)]
struct War {
    fights: usize,
    /// How many of them a patrol took part in.
    patrols: usize,
    /// The ships that each work lost: traders, patrols and raiders.
    lost: [usize; 3],
    surrendered: usize,
    dropped: u32,
    took: u32,
    helped: usize,
}

const WORKS: [&str; 3] = [
    "probe.trade:traffic/traders",
    "probe.trade:traffic/patrol",
    "probe.trade:traffic/raiders",
];

impl War {
    fn of(galaxy: &Galaxy) -> Self {
        let mut all = Self::default();
        let of = |fleet: UniverseId| {
            let of = galaxy.traffic.fleet(fleet)?.of;
            WORKS.iter().position(|name| of == id(name))
        };
        for event in &galaxy.told {
            match event.what {
                TrafficStep::Attacked(other) => {
                    all.fights += 1;
                    let is_patrol = |id| of(id) == Some(1);
                    all.patrols += usize::from(is_patrol(event.fleet) || is_patrol(other));
                }
                TrafficStep::Lost(_) => {
                    if let Some(work) = of(event.fleet) {
                        all.lost[work] += 1;
                    }
                }
                TrafficStep::Surrendered => all.surrendered += 1,
                TrafficStep::Dropped { units, .. } => all.dropped += units,
                TrafficStep::Took { units, .. } => all.took += units,
                _ => {}
            }
        }
        all
    }
}

/// Raiders wait for the traders at the stations, and patrols come to help.
fn raids() -> Result<String, String> {
    let mut galaxy = Galaxy::of(&at_war())?;
    let ore = galaxy.whole(ORE);
    let mut helped = BTreeSet::new();
    let mut longest = 0;
    let start = Instant::now();
    for second in 1..=12 * 3_600_u64 {
        galaxy.to(second * 1_000);
        for (key, fight) in galaxy.traffic.fights() {
            longest = longest.max(fight.seconds);
            if fight.helper.is_some() {
                helped.insert((key, fight.began_ms));
            }
        }
    }
    let took_ms = start.elapsed().as_secs_f64() * 1_000.0 / (12.0 * 3_600.0);
    let war = War {
        helped: helped.len(),
        ..War::of(&galaxy)
    };
    let after = galaxy.whole(ORE);
    let groups = |name: &str| {
        let own = (galaxy.traffic.fleets()).filter(|(_, fleet)| fleet.of == id(name));
        own.count()
    };
    let counts = WORKS.map(groups);
    // What goes down with a ship is gone, and nothing comes from nowhere.
    let gone = ore - after;
    let most_gone = f64::from(war.dropped - war.took) + war.lost[0] as f64 * 30.0;
    check(
        // The traders throw their goods away and flee, so hardly one of them is lost.
        war.fights >= 20
            && war.lost[1] > 0
            && war.lost[2] > 0
            && war.took > 0
            && war.took <= war.dropped
            && war.helped > 0
            && gone >= -0.001
            && gone <= most_gone + 0.001
            && counts == [TRADERS as usize, 5, 10],
        format!(
            "in 12 hours there were {} fights, {} of them with a patrol, and the longest one took {longest} s. In {} of them another group came to help. {} traders, {} ships of the patrols and {} raiders were lost, {} of them because they surrendered. {} units were thrown away, and raiders took {} of them. {gone} of {ore} units of ore are gone. A second costs {took_ms:.3} ms",
            war.fights,
            war.patrols,
            war.helped,
            war.lost[0],
            war.lost[1],
            war.lost[2],
            war.surrendered,
            war.dropped,
            war.took,
        ),
    )
}

/// The game was away for 30 days while there was war.
fn long_war() -> Result<String, String> {
    let new = Galaxy::of(&at_war())?;
    let days = 30 * 24 * HOUR_MS;
    let mut galaxy = new.clone();
    let start = Instant::now();
    galaxy.to(days);
    let took = start.elapsed().as_secs_f64();
    let mut exact = new;
    let start = Instant::now();
    let mut at = 0;
    while at < days {
        at += 50 * 60_000;
        exact.to(at.min(days));
    }
    let exactly = start.elapsed().as_secs_f64();
    let (short, long) = (War::of(&galaxy), War::of(&exact));
    let sum = |war: &War| war.lost.iter().sum::<usize>() as f64;
    let share = sum(&short) / sum(&long).max(1.0);
    check(
        took < 5.0 && (0.5..=2.0).contains(&share),
        format!(
            "30 days took {took:.2} s with {} fights and {:?} lost ships of traders, patrols and raiders. Without the long steps it takes {exactly:.2} s, with {} fights and {:?} lost ships",
            short.fights, short.lost, long.fights, long.lost
        ),
    )
}

/// The records of `systems` star systems, each with one planet that has a market, and of
/// `fleets` traders among them.
fn wide(systems: usize, fleets: usize) -> String {
    let mut text = String::from(
        "schema = 1\n\n[[records]]\nrecord = \"probe.trade:good/ore\"\n[records.fields]\nname = \"Ore\"\nprice = 40\n",
    );
    for nth in 0..systems {
        let (x, y) = (nth % 50, nth / 50);
        let (stock, per_hour) = match nth % 2 {
            0 => (4_000, 400),
            _ => (200, -400),
        };
        let _ = write!(
            text,
            r#"
[[records]]
record = "probe.trade:system/s{nth}"
[records.fields]
name = "S{nth}"
galaxy_km = [{}, {}, 0]
stars = ["probe.trade:body/sun{nth}"]

[[records]]
record = "probe.trade:body/sun{nth}"
[records.fields]
name = "Sun"
kind = "star"
radius_km = 500_000
space_radius_km = 7_000_000

[[records]]
record = "probe.trade:body/p{nth}"
[records.fields]
name = "P{nth}"
kind = "planet"
parent = "probe.trade:body/sun{nth}"
radius_km = 5_000
space_radius_km = 50_000
orbit = {{ radius_km = 90_000_000, period_days = 200, phase_deg = {} }}

[[records]]
record = "probe.trade:market/m{nth}"
[records.fields]
at = "probe.trade:body/p{nth}"
goods.ore = {{ good = "probe.trade:good/ore", stock = {stock}, most = 5_000, per_hour = {per_hour} }}
"#,
            x as u64 * 200_000_000_000_000,
            y as u64 * 200_000_000_000_000,
            nth % 360
        );
    }
    // Each record of traders knows eight star systems that lie beside each other.
    let groups = systems / 8;
    for group in 0..groups {
        let places: Vec<String> = (0..8)
            .map(|nth| format!("\"probe.trade:body/p{}\"", group * 8 + nth))
            .collect();
        let _ = write!(
            text,
            r#"
[[records]]
record = "probe.trade:traffic/t{group}"
[records.fields]
name = "Trader"
fleets = {}
ship = "kjk.vehicles:vehicle/courier"
hold = 30
always = true
places = [{}]
"#,
            fleets / groups,
            places.join(", ")
        );
    }
    text
}

/// What a second costs with 2,000 star systems and 5,000 fleets.
fn costs() -> Result<String, String> {
    let mut galaxy = Galaxy::unseen(&wide(2_000, 5_000))?;
    let (vehicles, catalog) = (Arc::clone(&galaxy.vehicles), Arc::clone(&galaxy.catalog));
    let skies = skies(&vehicles, &catalog);
    let next = &mut galaxy.next;
    galaxy.traffic.begin(skies, 0, &mut || {
        *next += 1;
        Some(UniverseId(*next))
    });
    let fleets = of_mod(&galaxy.traffic).count();
    // The trips of the first hour are planned while the game runs.
    let mut times = Vec::new();
    for second in 1..=2 * 3_600_u64 {
        let start = Instant::now();
        galaxy.to(second * 1_000);
        times.push(start.elapsed().as_secs_f64() * 1_000.0);
    }
    let first: f64 = times[..3_600].iter().sum::<f64>() / 3_600.0;
    let mean: f64 = times[3_600..].iter().sum::<f64>() / 3_600.0;
    times.sort_by(f64::total_cmp);
    let slow = times[times.len() * 99 / 100];
    // Where the ships are is asked every eighth tick, for an eighth of them in each tick.
    // The fastest of 40 rounds counts, because other programs can slow down some of them.
    let ids: Vec<UniverseId> = galaxy.traffic.fleets().map(|(id, _)| id).collect();
    let mut there = 0;
    let mut each = f64::MAX;
    for round in 0..40 {
        let start = Instant::now();
        for id in &ids {
            let at = 7_200_000 + round * 64;
            there += usize::from(galaxy.traffic.place(skies, *id, at).is_some());
        }
        each = each.min(start.elapsed().as_secs_f64() * 1_000.0 / 8.0);
    }
    let start = Instant::now();
    let events = galaxy.told.len();
    // A saved game has all of this. The design allows 8 MB for a whole save of this size.
    let saved_mb = galaxy.bytes().len() as f64 / 1e6;
    galaxy.to(30 * 24 * HOUR_MS);
    let gap = start.elapsed().as_secs_f64();
    check(
        fleets == 5_000 && mean < 0.5 && each < 0.15 && there > 0 && saved_mb < 4.0,
        format!(
            "{fleets} fleets in 2,000 star systems cost {mean:.3} ms in each second ({first:.3} ms in the first hour, and 1% of the seconds more than {slow:.3} ms), with {} events in two hours. To ask an eighth of them for their place takes {each:.3} ms. A save has {saved_mb:.1} MB for them. 30 days take {gap:.1} s",
            events
        ),
    )
}

/// Two players in a courier near the waystation, while the traders of the mod fly.
fn near_station(away_m: [f64; 3]) -> Result<Trip, String> {
    Trip::in_traffic(catalogs(TRADE)?, PORTS[0], away_m)
}

/// What a player near a station saw of the traffic.
#[derive(Debug, Default)]
struct Watched {
    /// How many groups were real at any time.
    came: BTreeSet<UniverseId>,
    /// The most ships at the same time.
    most: usize,
    /// How many times each group became real.
    times: BTreeMap<UniverseId, usize>,
    /// The groups that flew to the station and arrived there as real ships.
    arrived: usize,
    /// How far from the player ships appeared, the nearest and the farthest one.
    appeared: [f64; 2],
}

/// Everybody waits for `seconds`.
fn watch(trip: &mut Trip, seconds: f32, seen: &mut Watched) -> Result<(), String> {
    let mut input = TickInput::default();
    input.insert(PILOT, Command::default());
    let mut before: BTreeSet<UniverseId> = real(trip).keys().copied().collect();
    for _ in 0..(seconds * TICKS_A_SECOND as f32) as u64 {
        trip.tick(&input)?;
        let now = real(trip);
        for (fleet, crafts) in &now {
            if before.contains(fleet) {
                continue;
            }
            seen.came.insert(*fleet);
            *seen.times.entry(*fleet).or_default() += 1;
            for craft in crafts {
                let own = place_of(trip, trip.ship)?;
                let far = away(own, place_of(trip, *craft)?);
                let [near, wide] = &mut seen.appeared;
                (*near, *wide) = match *wide > 0.0 {
                    true => (near.min(far), wide.max(far)),
                    false => (far, far),
                };
            }
        }
        for event in trip.drive.universe.last_traffic() {
            let is_here = event.what == TrafficStep::Arrived(id(PORTS[0]));
            seen.arrived += usize::from(is_here && seen.came.contains(&event.fleet));
        }
        seen.most = seen.most.max(now.values().map(Vec::len).sum());
        before = now.into_keys().collect();
    }
    Ok(())
}

fn real(trip: &Trip) -> BTreeMap<UniverseId, Vec<SimId>> {
    let fleets = trip.drive.universe.real_fleets();
    fleets.map(|(id, crafts)| (id, crafts.collect())).collect()
}

/// Where the craft `id` is in the universe, in metres.
pub(crate) fn place_of(trip: &mut Trip, id: SimId) -> Result<[f64; 3], String> {
    let universe = &mut trip.drive.universe;
    let cell = universe.entity_cell(id).ok_or("a ship is in no cell")?;
    let frame = universe.frames()[&cell];
    let craft = universe.craft(id).and_then(|craft| craft.body);
    let at = frame
        .rot
        .turn(craft.ok_or("no such ship")?.body.pos.metres());
    Ok(std::array::from_fn(|axis| {
        frame.origin_mm[axis] as f64 / 1_000.0 + at[axis]
    }))
}

pub(crate) fn away(a: [f64; 3], b: [f64; 3]) -> f64 {
    speed(std::array::from_fn(|axis| a[axis] - b[axis]))
}

/// The ships of the traffic become real near a player and go on when nobody is near.
fn comes_near() -> Result<String, String> {
    let mut trip = near_station([3_000.0, 2_000.0, 500.0])?;
    let station = trip.drive.universe.station_craft(id(PORTS[0]));
    let station = station.ok_or("the station is not there")?;
    let middle = place_of(&mut trip, station)?;
    let ore = trade_goods(&trip, ORE);
    let mut seen = Watched::default();
    let start = Instant::now();
    watch(&mut trip, 180.0, &mut seen)?;
    let took = start.elapsed().as_secs_f64() * 1_000.0 / (180.0 * TICKS_A_SECOND as f64);
    let real_now = real(&trip).len();
    // Once on the way to the station, and once more when a trader leaves again.
    let most_times = seen.times.values().copied().max().unwrap_or(0);
    let ore_after = trade_goods(&trip, ORE);
    // The player flies away from the station and from all others.
    let mut left = Vec::new();
    trip.goes(Goal::Cruise(None))?;
    trip.fly(ahead(1.0), 60.0)?;
    left.push(real(&trip).len());
    let own = trip.drive.universe.station_craft(id(PORTS[0]));
    let fleets = of_mod(trip.drive.universe.traffic()).count();
    let lost = (trip.drive.universe.traffic().fleets())
        .filter(|(_, fleet)| fleet.ships.is_empty())
        .count();
    check(
        speed(middle) < 0.01
            && seen.came.len() >= 5
            && seen.arrived >= 1
            && seen.most <= 24
            && seen.appeared[1] <= 9_010.0
            && most_times <= 2
            && real_now > 0
            && left == [0]
            && own == Some(station)
            && fleets == TRADERS as usize
            && lost == 0
            && (ore - ore_after).abs() < 0.001,
        format!(
            "the station is {:.3} m from its place. In 3 minutes {} groups came near, at most {most_times} times each, {} of them arrived, and at most {} ships were there at once. They appeared {:.0} to {:.0} m away. A tick took {took:.2} ms. After the player had left, {left:?} groups were real, and all {fleets} are there. {lost} were lost. There were {ore} units of ore before and {ore_after} after it",
            speed(middle),
            seen.came.len(),
            seen.arrived,
            seen.most,
            seen.appeared[0],
            seen.appeared[1],
        ),
    )
}

/// Ships become real as far away as the sensors of the player find them.
fn far_sensors() -> Result<String, String> {
    // The sensors of a courier reach 8 km. They find a ship with this signature 11.2 km away.
    let louder = "\n[[records]]\nrecord = \"kjk.vehicles:vehicle/courier\"\n[records.fields]\nsignature = 1.4\n";
    let text = format!("{TRADE}{louder}");
    let mut trip = Trip::in_traffic(catalogs(&text)?, PORTS[0], [3_000.0, 2_000.0, 500.0])?;
    let mut seen = Watched::default();
    let (mut found, mut farthest) = (BTreeSet::new(), 0.0);
    for _ in 0..180 {
        watch(&mut trip, 1.0, &mut seen)?;
        let ship = trip.ship;
        let own = place_of(&mut trip, ship)?;
        let cell = (trip.drive.universe.entity_cell(trip.ship)).ok_or("the ship is in no cell")?;
        let cell = (trip.drive.universe.cell_mut(cell)).ok_or("the cell is not there")?;
        let contacts = cell.snapshot().contacts.of(trip.ship).to_vec();
        for contact in contacts {
            let Ok(at) = place_of(&mut trip, contact.craft) else {
                continue;
            };
            let far = away(own, at);
            if far > 9_100.0 {
                found.insert(contact.craft);
                farthest = f64::max(farthest, far);
            }
        }
    }
    check(
        seen.came.len() >= 5
            && seen.appeared[1] > 9_100.0
            && seen.appeared[1] <= 11_210.0
            && !found.is_empty()
            && seen.most <= 24,
        format!(
            "in 3 minutes {} groups appeared {:.0} to {:.0} m away. The sensors of the player found {} ships more than 9.1 km away, the farthest one at {farthest:.0} m. At most {} ships were there at once",
            seen.came.len(),
            seen.appeared[0],
            seen.appeared[1],
            found.len(),
            seen.most,
        ),
    )
}

/// How many units of `good` the markets and the ships have together.
fn trade_goods(trip: &Trip, good: &str) -> f64 {
    let traffic = trip.drive.universe.traffic();
    let catalog = trip.drive.level.universe();
    let markets = catalog
        .markets()
        .flat_map(|own| traffic.shelves(catalog, own.at));
    let ships = traffic.fleets().filter_map(|(_, fleet)| fleet.cargo);
    markets
        .filter(|shelf| shelf.good == id(good))
        .map(|shelf| shelf.stock)
        .chain(
            ships
                .filter(|(carried, _)| *carried == id(good))
                .map(|(_, units)| f64::from(units)),
        )
        .sum()
}

/// A trader that is shot down is lost, and another one comes for it later.
fn shot_down() -> Result<String, String> {
    let mut trip = near_station([3_000.0, 2_000.0, 500.0])?;
    let mut seen = Watched::default();
    watch(&mut trip, 20.0, &mut seen)?;
    let (fleet, crafts) = real(&trip).into_iter().next().ok_or("no trader came")?;
    let victim = crafts[0];
    let cell = (trip.drive.universe.entity_cell(victim)).ok_or("the trader is in no cell")?;
    if let Some(cell) = trip.drive.universe.cell_mut(cell) {
        cell.sim_mut().change_craft(victim, |craft| {
            if let Some(systems) = &mut craft.systems {
                systems.hull = 0;
            }
        });
    }
    let mut told = Vec::new();
    let mut input = TickInput::default();
    input.insert(PILOT, Command::default());
    for _ in 0..2 * TICKS_A_SECOND {
        trip.tick(&input)?;
        let events = trip.drive.universe.last_traffic().iter();
        told.extend(
            events
                .filter(|event| event.fleet == fleet)
                .map(|event| event.what),
        );
    }
    let is_there = trip.drive.universe.entity_cell(victim).is_some();
    let is_gone = (trip.drive.universe.traffic().fleet(fleet)).map(|own| own.ships.len());
    let until = (trip.drive.universe.traffic().fleet(fleet)).map(|own| own.stay.until_ms());
    let after_s = until.map_or(0, |until| {
        until.saturating_sub(trip.drive.universe.galaxy_ms())
    });
    // The wreck drifts on, and the player flies away from it.
    let ship = trip.ship;
    let mut left_m = 0.0;
    for _ in 0..300 {
        let wreck = place_of(&mut trip, victim)?;
        left_m = away(wreck, place_of(&mut trip, ship)?);
        trip.fly(ahead(1.0), 1.0)?;
        if trip.drive.universe.entity_cell(victim).is_none() {
            break;
        }
    }
    let is_cleared = trip.drive.universe.entity_cell(victim).is_none();
    check(
        told == [TrafficStep::Lost(0)]
            && is_there
            && is_gone == Some(0)
            && is_cleared
            && left_m > 11_000.0
            && (1_700_000..=1_800_000).contains(&after_s),
        format!(
            "the group heard {told:?}. The wreck stayed {is_there} and was gone {is_cleared} when the player was {left_m:.0} m away. A new trader comes in {:.0} s",
            after_s as f64 / 1_000.0
        ),
    )
}

/// Two players in a courier near the waystation, while there is war. More patrols than usual
/// fly there, because fights with traders are over too soon.
fn near_war(away_m: [f64; 3]) -> Result<Trip, String> {
    let (few, many) = ("fleets = 5\n", "fleets = 15\n");
    let war = at_war();
    if !war.contains(few) {
        return Err("there are other numbers of patrols than before".into());
    }
    Trip::in_traffic(catalogs(&war.replace(few, many))?, PORTS[0], away_m)
}

/// The ship of the players is at `at` at once, in metres from the middle of the station.
pub(crate) fn put_at(trip: &mut Trip, at: [f64; 3]) -> Result<(), String> {
    let ship = trip.ship;
    let universe = &mut trip.drive.universe;
    let cell = universe.entity_cell(ship).ok_or("the ship is in no cell")?;
    let frame = universe.frames()[&cell];
    let from = frame.origin_mm.map(|part| part as f64 / 1_000.0);
    let way = std::array::from_fn(|axis| at[axis] - from[axis]);
    let place = CraftPos::from_metres(frame.rot.inverse().turn(way)).ok_or("that is too far")?;
    let cell = universe.cell_mut(cell).ok_or("the cell does not run")?;
    cell.sim_mut().change_craft(ship, |craft| {
        if let Some(body) = &mut craft.body {
            body.body.pos = place;
        }
    });
    Ok(())
}

/// Everybody waits until a fight goes on near the station that lasts for some time yet. In a
/// short one somebody only flees. The answer has its number and its place.
fn wait_for_fight(trip: &mut Trip) -> Result<(UniverseId, [f64; 3], [UniverseId; 2]), String> {
    let mut input = TickInput::default();
    input.insert(PILOT, Command::default());
    for _ in 0..5_400 * TICKS_A_SECOND {
        trip.tick(&input)?;
        let now = trip.drive.universe.galaxy_ms();
        let found = (trip.drive.universe.traffic().fights()).find(|(_, fight)| {
            fight.place == id(PORTS[0])
                && fight.began_ms + 10_000 < now
                && now + 100_000 < fight.until_ms()
        });
        if let Some((key, fight)) = found {
            let at = fight.at_mm.map(|part| part as f64 / 1_000.0);
            return Ok((key, at, fight.sides));
        }
    }
    Err("nobody fought near the station for long in 90 minutes".into())
}

/// How much is left of the hull of each of the crafts `ids`. `None` for one that is gone.
fn hulls(trip: &mut Trip, ids: &[SimId]) -> Vec<Option<i32>> {
    let hull = |craft: sim::craft::CraftState| Some(craft.systems?.hull);
    (ids.iter())
        .map(|id| trip.drive.universe.craft(*id).and_then(hull))
        .collect()
}

/// What a player saw who came to a fight and left it again.
struct Visit {
    is_right: bool,
    /// Somebody was hit while the player was there. Raiders can also flee from patrols
    /// before that.
    was_hit: bool,
    says: String,
}

/// The players wait far away for a fight, come to it, watch it for up to two minutes and leave.
fn visit(trip: &mut Trip, away: [f64; 3]) -> Result<Visit, String> {
    put_at(trip, away)?;
    trip.fly(Command::default(), 2.0)?;
    let (key, at, sides) = wait_for_fight(trip)?;
    let ships = |trip: &Trip| {
        sides.map(|id| {
            let fleet = trip.drive.universe.traffic().fleet(id);
            fleet.map_or(0, |fleet| fleet.ships.len())
        })
    };
    let before = ships(trip);
    let far = real(trip).len();
    put_at(trip, [at[0] + 1_500.0, at[1], at[2] + 1_500.0])?;
    trip.fly(Command::default(), 2.0)?;
    let is_over = (trip.drive.universe.traffic().fights()).all(|(id, _)| id != key);
    let there = real(trip);
    let crafts: Vec<SimId> = (sides.iter())
        .filter_map(|id| there.get(id))
        .flatten()
        .copied()
        .collect();
    let after = ships(trip);
    // They go on with it, and somebody is hit.
    let start = hulls(trip, &crafts);
    let mut lost = 0;
    let mut seconds = 0;
    let mut were_all_there = 0;
    while seconds < 120 && (lost == 0 || seconds < 5) {
        trip.fly(Command::default(), 1.0)?;
        seconds += 1;
        let now = hulls(trip, &crafts);
        // Who is gone was not shot down, because a wreck stays for a while.
        let own = start
            .iter()
            .zip(&now)
            .map(|(start, now)| match (start, now) {
                (Some(start), Some(now)) => start - now,
                _ => 0,
            });
        lost = lost.max(own.sum());
        if now.iter().all(Option::is_some) {
            were_all_there = seconds;
        }
    }
    let left = ships(trip);
    put_at(trip, away)?;
    trip.fly(Command::default(), 2.0)?;
    let still = real(trip).len();
    let goes_on = (trip.drive.universe.traffic().fights()).any(|(id, _)| sides.contains(&id));
    let is_one_gone = left.contains(&0);
    let was_hit = lost > 0;
    Ok(Visit {
        is_right: far == 0
            && is_over
            && crafts.len() == after[0] + after[1]
            && !crafts.is_empty()
            && after[0] <= before[0]
            && after[1] <= before[1]
            && still == 0
            && (!was_hit || goes_on || is_one_gone || were_all_there < seconds),
        was_hit,
        says: format!(
            "{before:?} ships fought near the station, and {far} groups were real. When the player came, {} crafts were there for {after:?} ships. In {seconds} s they lost {lost} hull points, {left:?} ships were left, and all of them were there for {were_all_there} s. When the player had gone, {still} groups were real, and the fight goes on {goes_on}",
            crafts.len(),
        ),
    })
}

/// A player comes to a fight that began while nobody was there, and leaves it again.
fn joins_fight() -> Result<String, String> {
    const MOST_VISITS: usize = 4;
    let away = [60_000.0, 0.0, 0.0];
    let mut trip = near_war(away)?;
    let mut said: Vec<String> = Vec::new();
    for _ in 0..MOST_VISITS {
        let visit =
            visit(&mut trip, away).map_err(|why| format!("{why} | {}", said.join(" | ")))?;
        said.push(visit.says);
        if visit.was_hit || !visit.is_right {
            return check(
                visit.is_right,
                format!("fight {}: {}", said.len(), said.join(" | ")),
            );
        }
    }
    Err(format!("nobody was hit: {}", said.join(" | ")))
}

/// The same fight is the same after loads, with the cells in the other order, and in a
/// recording.
fn repeats_war() -> Result<String, String> {
    let run = |saves: bool, backwards: bool, records: bool| -> Result<Trip, String> {
        let mut trip = near_war([3_000.0, 2_000.0, 500.0])?;
        trip.backwards = backwards;
        if records {
            trip.recording = Some(UniverseRecording::start(&mut trip.drive.universe));
        }
        for part in 0..6 {
            if part == 4 {
                trip.goes(Goal::Cruise(None))?;
                trip.fly(ahead(1.0), 25.0)?;
            } else {
                trip.fly(Command::default(), 25.0)?;
            }
            if saves {
                trip.reload()?;
            }
        }
        Ok(trip)
    };
    let mut plain = run(false, false, true)?;
    let (saved, turned) = (run(true, false, false)?, run(false, true, false)?);
    let recording = plain.recording.take().ok_or("there is no recording")?;
    let level = plain.drive.level.clone();
    let replayed = UniverseRecording::decode(&recording.encode())
        .map_err(|error| error.to_string())?
        .replay(|cell| level_for(cell, &level));
    let why = replayed.as_ref().err().cloned().unwrap_or_else(String::new);
    let fights = plain.drive.universe.traffic().fights().count();
    check(
        plain.hash == saved.hash && plain.hash == turned.hash && replayed.is_ok() && fights > 0,
        format!(
            "{fights} fights went on at the end. Equal after loads {}, with the cells in the other order {}, in a recording {} {why}",
            plain.hash == saved.hash,
            plain.hash == turned.hash,
            replayed.is_ok()
        ),
    )
}

/// The same is the same after loads, with the cells in the other order, and in a recording.
fn repeats() -> Result<String, String> {
    let run = |saves: bool, backwards: bool, records: bool| -> Result<Trip, String> {
        let mut trip = near_station([3_000.0, 2_000.0, 500.0])?;
        trip.backwards = backwards;
        if records {
            trip.recording = Some(UniverseRecording::start(&mut trip.drive.universe));
        }
        for part in 0..4 {
            if part == 3 {
                trip.goes(Goal::Cruise(None))?;
                trip.fly(ahead(1.0), 25.0)?;
            } else {
                trip.fly(Command::default(), 15.0)?;
            }
            if saves {
                trip.reload()?;
            }
        }
        Ok(trip)
    };
    let mut plain = run(false, false, true)?;
    let (saved, turned) = (run(true, false, false)?, run(false, true, false)?);
    let recording = plain.recording.take().ok_or("there is no recording")?;
    let level = plain.drive.level.clone();
    let replayed = UniverseRecording::decode(&recording.encode())
        .map_err(|error| error.to_string())?
        .replay(|cell| level_for(cell, &level));
    let why = replayed.as_ref().err().cloned().unwrap_or_else(String::new);
    check(
        plain.hash == saved.hash && plain.hash == turned.hash && replayed.is_ok(),
        format!(
            "equal after loads {}, with the cells in the other order {}, in a recording {} {why}",
            plain.hash == saved.hash,
            plain.hash == turned.hash,
            replayed.is_ok()
        ),
    )
}

/// The probe group `traffic near a player`.
pub fn near_probes() -> Checks {
    vec![
        ("ships come near and go on", comes_near()),
        ("sensors that reach far find far ships", far_sensors()),
        ("a trader is shot down", shot_down()),
        ("a ship without its cargo stays empty", empty_ships()),
        (
            "traffic that is saved, turned round and replayed",
            repeats(),
        ),
    ]
}

/// The probe group `raids near a player`.
pub fn war_probes() -> Checks {
    vec![
        ("a player comes to a fight and leaves it", joins_fight()),
        (
            "a war that is saved, turned round and replayed",
            repeats_war(),
        ),
    ]
}

/// The probe group `traffic`.
/// The star system that comes with kjk has traders between its two planets.
fn of_kjk() -> Result<String, String> {
    let mut galaxy = Galaxy::of("")?;
    let [prime, cinder] = ["halvane_prime", "cinder"].map(|name| format!("kjk.space:body/{name}"));
    const FOOD: &str = "kjk.space:good/food";
    galaxy.to(1);
    let before = galaxy.stock(&prime, FOOD);
    galaxy.to(12 * 3_600_000);
    let fleets = galaxy.traffic.fleets().count();
    let (after, there) = (galaxy.stock(&prime, FOOD), galaxy.stock(&cinder, FOOD));
    check(
        fleets == 3 && after < 1_000.0 && there > 0.0,
        format!(
            "{fleets} groups of traders. Halvane Prime had {before:.0} units of food and has {after:.0} after 12 hours, and Cinder has {there:.0}"
        ),
    )
}

pub fn probes() -> Checks {
    vec![
        ("the traders of Halvane", of_kjk()),
        ("200 traders carry goods while nobody looks", trades()),
        ("the traffic is the same with any steps", any_step()),
        ("a loaded game has the same traffic", loads()),
        (
            "a fight goes on after a load with other records",
            changed_fight(),
        ),
        (
            "a ship that surrenders loses only its own cargo",
            keeps_other_part(),
        ),
        (
            "ships of a group have equal parts of the cargo",
            equal_parts(),
        ),
        ("the ships of a trip are where they can be", flies()),
        ("a game that was away for 30 days", long_gap()),
        ("raiders and patrols fight while nobody looks", raids()),
        ("30 days of war", long_war()),
        ("what 5,000 fleets cost", costs()),
    ]
}
