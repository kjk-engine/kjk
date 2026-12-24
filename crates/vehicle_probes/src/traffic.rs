//! Checks of the ships that fly between star systems while no player is near.
//!
//! A mod adds two star systems, four stations and 200 traders. The fifth station and the
//! third star system are those that come with kjk. Nobody makes or uses up the ore of the
//! mod, so its amount shows whether a trader ever loses or doubles something.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::sync::Arc;
use std::time::Instant;

use record::{ContentRecords, parse_record_toml};
use sim::action::Goal;
use sim::probe::{Checks, check};
use sim::{Command, TickInput, UniverseRecording};
use sim_core::quat::{DVec3, dot};
use sim_core::wire::{ByteReader, Writer};
use sim_core::{InternId, SimId, UniverseId};
use sim_world::engine::EngineBuilder;
use space_api::{
    GeneratedGalaxies, HOUR_MS, Skies, SpacePlugins, Stay, Traffic, TrafficEvent, TrafficStep,
    UniverseCatalog, Whereabouts,
};

use crate::travel::{PILOT, Trip, level_for};
use crate::{TICKS_A_SECOND, ahead, checked};

const SEED: u64 = 77;

pub(crate) const HALVANE: &str = "kjk.space:system/halvane";
const ORE: &str = "probe.trade:good/ore";
const FOOD: &str = "probe.trade:good/food";
const TRADERS: u32 = 200;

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

pub(crate) fn id(name: &str) -> InternId {
    InternId::of(name)
}

/// The vehicles and the star systems of kjk together with those of the mod `text`.
pub(crate) fn catalogs(
    text: &str,
) -> Result<(vehicle_api::VehicleCatalog, UniverseCatalog), String> {
    let mut records: ContentRecords = vehicle_builtin::records()?;
    records.add(space_builtin::records()?)?;
    let own = parse_record_toml(text, "trade.rec.toml").map_err(|error| error.to_string())?;
    let records = records.with(&[("probe.trade".to_string(), own)])?;
    let vehicles = checked(&records)?;
    let mut engine = EngineBuilder::new();
    space_builtin::register(&mut engine).map_err(|error| error.to_string())?;
    let plugins = SpacePlugins::of(&engine.build());
    let kept = GeneratedGalaxies::default();
    let universe = space_builtin::catalog(&records, &vehicles, &plugins, &kept)
        .map_err(|problems| record::list_problems(&problems))?;
    Ok((vehicles, universe))
}

/// A galaxy whose ships fly, without any cells and players.
struct Galaxy {
    catalog: Arc<UniverseCatalog>,
    traffic: Traffic,
    next: u64,
    told: Vec<TrafficEvent>,
}

impl Galaxy {
    /// A player comes into the star system `system` at the start.
    fn new(catalog: &Arc<UniverseCatalog>, system: &str) -> Self {
        let mut all = Self {
            catalog: Arc::clone(catalog),
            traffic: Traffic::default(),
            next: 1,
            told: Vec::new(),
        };
        all.touch(system, 0);
        all
    }

    fn touch(&mut self, system: &str, now_ms: u64) {
        let skies = Skies {
            catalog: &self.catalog,
            seed: SEED,
        };
        let next = &mut self.next;
        self.traffic.touch(skies, id(system), now_ms, &mut || {
            *next += 1;
            Some(UniverseId(*next))
        });
    }

    fn to(&mut self, to_ms: u64) {
        let skies = Skies {
            catalog: &self.catalog,
            seed: SEED,
        };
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
        (self.traffic.shelves(&self.catalog, id(place)).iter())
            .find(|shelf| shelf.good == id(good))
            .map_or(0.0, |shelf| shelf.stock)
    }

    fn bytes(&self) -> Vec<u8> {
        let mut out = Writer::default();
        self.traffic.encode(&mut out);
        out.0
    }
}

fn galaxy() -> Result<Galaxy, String> {
    Ok(Galaxy::new(&Arc::new(catalogs(TRADE)?.1), HALVANE))
}

/// 200 traders carry goods between five stations in three star systems, and nobody is there
/// to see it.
fn trades() -> Result<String, String> {
    let mut galaxy = galaxy()?;
    let (ore, fleets) = (galaxy.whole(ORE), galaxy.traffic.fleets().count());
    let empty = galaxy.stock(PORTS[1], ORE);
    for second in 1..=12 * 3_600_u64 {
        galaxy.to(second * 1_000);
    }
    let mut sold = 0_u64;
    let mut trips = 0;
    let mut seen = BTreeSet::new();
    for event in &galaxy.told {
        match event.what {
            TrafficStep::Traded {
                at,
                units,
                sold: true,
                ..
            } => {
                sold += u64::from(units);
                seen.insert(at);
            }
            TrafficStep::Arrived(_) => trips += 1,
            _ => {}
        }
    }
    let after = galaxy.whole(ORE);
    let brought = galaxy.stock(PORTS[1], ORE);
    let poorest = (galaxy.traffic.fleets().map(|(_, fleet)| fleet.credits)).min();
    let mean: i64 = galaxy
        .traffic
        .fleets()
        .map(|(_, fleet)| fleet.credits)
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
            poorest.unwrap_or_default(),
        ),
    )
}

/// It does not matter how often somebody asks for the traffic.
fn any_step() -> Result<String, String> {
    let catalog = Arc::new(catalogs(TRADE)?.1);
    let end = 50 * 60_000;
    let run = |step: u64| {
        let mut galaxy = Galaxy::new(&catalog, HALVANE);
        let mut at = 0;
        while at < end {
            at = (at + step).min(end);
            galaxy.to(at);
        }
        galaxy
    };
    let (ticks, seconds, whole) = (run(8), run(1_000), run(end));
    check(
        ticks.told == seconds.told
            && ticks.told == whole.told
            && ticks.traffic == seconds.traffic
            && ticks.traffic == whole.traffic
            && !whole.told.is_empty(),
        format!(
            "50 minutes in steps of 8 ms, of a second and in one step had {}, {} and {} events, and the same end",
            ticks.told.len(),
            seconds.told.len(),
            whole.told.len()
        ),
    )
}

/// A game that is loaded goes on in the same way.
fn loads() -> Result<String, String> {
    let mut galaxy = galaxy()?;
    galaxy.to(40 * 60_000);
    let bytes = galaxy.bytes();
    let read = Traffic::decode(&mut ByteReader::new("traffic", &bytes))
        .map_err(|error| error.to_string())?;
    let is_same = read == galaxy.traffic;
    let mut other = Galaxy {
        catalog: Arc::clone(&galaxy.catalog),
        traffic: read,
        next: galaxy.next,
        told: Vec::new(),
    };
    galaxy.told.clear();
    galaxy.to(90 * 60_000);
    other.to(90 * 60_000);
    check(
        is_same && galaxy.told == other.told && galaxy.bytes() == other.bytes(),
        format!(
            "{} bytes hold everything, and {} events after that are the same",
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
    let mut galaxy = galaxy()?;
    let catalog = Arc::clone(&galaxy.catalog);
    let skies = Skies {
        catalog: &catalog,
        seed: SEED,
    };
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
    let catalog = Arc::new(catalogs(TRADE)?.1);
    let days = 30 * 24 * HOUR_MS;
    let mut galaxy = Galaxy::new(&catalog, HALVANE);
    let ore = galaxy.whole(ORE);
    let start = Instant::now();
    galaxy.to(days);
    let took = start.elapsed().as_secs_f64();
    let ore_after = galaxy.whole(ORE);
    let mut exact = Galaxy::new(&catalog, HALVANE);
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
    let catalog = Arc::new(catalogs(&wide(2_000, 5_000))?.1);
    let mut galaxy = Galaxy {
        catalog: Arc::clone(&catalog),
        traffic: Traffic::default(),
        next: 1,
        told: Vec::new(),
    };
    let skies = Skies {
        catalog: &catalog,
        seed: SEED,
    };
    let next = &mut galaxy.next;
    galaxy.traffic.begin(skies, 0, &mut || {
        *next += 1;
        Some(UniverseId(*next))
    });
    let fleets = galaxy.traffic.fleets().count();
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
    let ids: Vec<UniverseId> = galaxy.traffic.fleets().map(|(id, _)| id).collect();
    let start = Instant::now();
    let mut there = 0;
    let rounds = 40;
    for round in 0..rounds {
        for id in &ids {
            let at = 7_200_000 + round * 64;
            there += usize::from(galaxy.traffic.place(skies, *id, at).is_some());
        }
    }
    let each = start.elapsed().as_secs_f64() * 1_000.0 / rounds as f64 / 8.0;
    let start = Instant::now();
    let events = galaxy.told.len();
    galaxy.to(30 * 24 * HOUR_MS);
    let gap = start.elapsed().as_secs_f64();
    check(
        fleets == 5_000 && mean < 0.5 && each < 0.15 && there > 0,
        format!(
            "{fleets} fleets in 2,000 star systems cost {mean:.3} ms in each second ({first:.3} ms in the first hour, and 1% of the seconds more than {slow:.3} ms), with {} events in two hours. To ask an eighth of them for their place takes {each:.3} ms. 30 days take {gap:.1} s",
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
fn place_of(trip: &mut Trip, id: SimId) -> Result<[f64; 3], String> {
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

fn away(a: [f64; 3], b: [f64; 3]) -> f64 {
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
    let fleets = trip.drive.universe.traffic().fleets().count();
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
    // Nobody is near the wreck any longer.
    let wreck = place_of(&mut trip, victim)?;
    trip.goes(Goal::Cruise(None))?;
    trip.fly(ahead(1.0), 60.0)?;
    let ship = trip.ship;
    let left_m = away(wreck, place_of(&mut trip, ship)?);
    let is_cleared = trip.drive.universe.entity_cell(victim).is_none();
    check(
        told == [TrafficStep::Lost(0)]
            && is_there
            && is_gone == Some(0)
            && is_cleared
            && (1_700_000..=1_800_000).contains(&after_s),
        format!(
            "the group heard {told:?}. The wreck stayed {is_there} and was gone {is_cleared} when the player was {left_m:.0} m away. A new trader comes in {:.0} s",
            after_s as f64 / 1_000.0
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
    let why = replayed.as_ref().err().cloned().unwrap_or_default();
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
        ("a trader is shot down", shot_down()),
        (
            "traffic that is saved, turned round and replayed",
            repeats(),
        ),
    ]
}

/// The probe group `traffic`.
pub fn probes() -> Checks {
    vec![
        ("200 traders carry goods while nobody looks", trades()),
        ("the traffic is the same with any steps", any_step()),
        ("a loaded game has the same traffic", loads()),
        ("the ships of a trip are where they can be", flies()),
        ("a game that was away for 30 days", long_gap()),
        ("what 5,000 fleets cost", costs()),
    ]
}
