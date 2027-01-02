//! Checks of mods that take part in decisions about space: what sensors find, which crafts have
//! full detail, how ships travel, what goods cost, what traders do, who is at a point of interest
//! and which star systems a galaxy has.
//!
//! The rules here are native. The test guest `mechanic` has the same ones, and `mods.rs` compares
//! what the two do.

use std::collections::BTreeSet;
use std::fmt::Write;
use std::sync::Arc;

use record::{ContentRecords, RecordPatch, parse_record_toml};
use serde_json::json;
use sim::action::Goal;
use sim::probe::{Checks, check};
use sim::{Command, TravelStep};
use sim_core::wire::Writer;
use sim_core::{InternId, SimRng, UniverseId};
use sim_world::contacts::{ContactLevel, SensorContact};
use sim_world::engine::EngineBuilder;
use space_api::{
    Arrival, Cruising, Deal, Departure, EconomyChange, EncounterChange, GeneratedGalaxies,
    GeneratedRecord, GoodAsk, Groups, HOUR_MS, JumpPlan, Refusal, SECTOR_KM, Skies, SpacePlugins,
    Spot, Stage, SystemGenerator, Trader, Traffic, TrafficStep, TravelAnswer, TravelAsk,
    TravelChange, TravelQuestion, UniverseCatalog, Visit, sector_of,
};
use vehicle_api::records::{EncounterGroup, EncounterSide};
use vehicle_api::{
    DetailChange, DetailLook, Provided, Reading, SensorChange, SensorLook, VehicleCatalog,
    VehicleModels, Way,
};

use crate::battle::line_up;
use crate::detail::{FAR_M, VOLLEY, fewer, skirmish, watch};
use crate::guns::Fight;
use crate::sensors::known_of;
use crate::traffic::{HALVANE, TRADE, attacks, id};
use crate::travel::Trip;
use crate::{BIKE, COURIER};

/// The id of the mod, also when it is native. The test guest has the same one, so everything in
/// the two worlds has the same numbers.
pub(crate) const MOD: &str = "mechanic";
const GALAXY: &str = "mechanic:galaxy/spiral";
const SPIRAL: &str = "mechanic:spiral";
const LANE: &str = "mechanic:lane/halvane_orrin";
const ORRIN: &str = "mechanic:station/orrin_high";
const WAYSTATION: &str = "kjk.space:station/halvane_waystation";
const WRECK: &str = "mechanic:poi/wreck";
const DUEL: &str = "mechanic:encounter/duel";
const ORE: &str = "mechanic:good/ore";

/// The sectors of the mod's galaxy that somebody was in.
const SECTORS: [[i32; 3]; 2] = [[0, 0, 0], [-2, 1, 3]];
/// How many star systems a sector has.
const SYSTEMS: i64 = 12;
/// How many units a trader buys at most.
const BUYS: u32 = 5;

/// What the mod has besides the stations and the traders of `traffic.rs`. The traders that kjk
/// has in Halvane fly couriers here, because the test guest makes the rules about travel go wrong
/// for every freighter.
const PLACES: &str = r#"
[[records]]
record = "mechanic:lane/halvane_orrin"
[records.fields]
from = "kjk.space:system/halvane"
to = "mechanic:system/orrin"

[[records]]
record = "mechanic:poi/wreck"
[records.fields]
name = "Wreck"
parent = "kjk.space:body/halvane_prime"
what = "battle"
orbit = { radius_km = 60_000, period_days = 2 }

[[records]]
record = "mechanic:encounter/duel"
[records.fields.groups.one]
ship = "kjk.vehicles:vehicle/courier"
pilot = "kjk.vehicles:pilot/raider"

[[records]]
record = "kjk.space:traffic/halvane_traders"
[records.fields]
ship = "kjk.vehicles:vehicle/courier"
"#;

const SPIRAL_GALAXY: &str = r#"
[[records]]
record = "mechanic:galaxy/spiral"
[records.fields]
name = "Spiral"
generator = "mechanic:spiral"
seed = 5
"#;

/// The records of the mod. Without its generator there is no galaxy that needs it.
pub(crate) fn text(has_galaxy: bool) -> String {
    let galaxy = if has_galaxy { SPIRAL_GALAXY } else { "" };
    TRADE.replace("probe.trade", MOD) + PLACES + galaxy
}

/// How the mod takes part.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum How {
    /// It has nothing to say.
    Not,
    /// It changes what kjk decides.
    Modifies,
    /// It decides only about bikes, about the lane and about ore.
    Claims,
}

/// A game with the mod.
pub(crate) struct Rules {
    pub vehicles: VehicleCatalog,
    pub universe: UniverseCatalog,
}

impl Rules {
    pub fn of(
        (models, plugins): (&VehicleModels, &SpacePlugins),
        patches: &[(String, Vec<RecordPatch>)],
    ) -> Result<Self, String> {
        let mut records: ContentRecords = vehicle_builtin::records()?;
        records.add(space_builtin::records()?)?;
        let records = records.with(patches)?;
        let vehicles = vehicle_builtin::catalog(&records, models)
            .map_err(|problems| record::list_problems(&problems))?;
        let mut kept = GeneratedGalaxies::default();
        kept.sectors
            .extend(SECTORS.map(|sector| (id(GALAXY), sector)));
        let universe = space_builtin::catalog(&records, &vehicles, plugins, &kept)
            .map_err(|problems| record::list_problems(&problems))?;
        Ok(Self { vehicles, universe })
    }

    pub fn native(how: How) -> Result<Self, String> {
        let mut engine = EngineBuilder::new();
        space_builtin::register(&mut engine).map_err(|error| error.to_string())?;
        let mut space = SpacePlugins::of(&engine.build());
        let mut models = vehicle_builtin::models();
        let way = |claims: &str| match how {
            How::Claims => Way::Claim(BTreeSet::from([id(claims)])),
            _ => Way::Modify,
        };
        if how != How::Not {
            let added = (models.add_sensor_change(native(Arc::new(Eyes), way(BIKE))))
                .and_then(|()| models.add_detail_change(native(Arc::new(Far), way(BIKE))))
                .and_then(|()| space.travels.add_change(native(Arc::new(Slow), way(LANE))))
                .and_then(|()| (space.economies).add_change(native(Arc::new(Hourly), way(ORE))))
                .and_then(|()| {
                    (space.encounters).add_change(native(Arc::new(Visitors), way(HALVANE)))
                })
                .and_then(|()| space.generators.add(Arc::new(Spiral)));
            added.map_err(|error| error.to_string())?;
        }
        let own = parse_record_toml(&text(how != How::Not), "rules.rec.toml")
            .map_err(|error| error.to_string())?;
        Self::of((&models, &space), &[(MOD.to_string(), own)])
    }
}

/// What a native crate with the id of the mod has for a decision.
fn native<T: ?Sized>(does: Arc<T>, way: Way) -> Provided<T> {
    Provided {
        by: MOD.to_string(),
        mod_index: None,
        way,
        does,
    }
}

/// A craft sees half as far again as usual, and it never finishes a scan.
struct Eyes;

impl SensorChange for Eyes {
    fn reach(&self) -> f32 {
        2.0
    }

    fn change(&self, looks: &[SensorLook<'_>], found: &mut [Option<Reading>], _: usize) -> usize {
        for (look, found) in looks.iter().zip(found) {
            let far_m = look.senses[0].sensors_m * look.senses[1].signature * 1.5;
            let level = |level| Reading { level, scan_ms: 0 };
            match found {
                None if !look.is_hidden && look.far_m <= far_m => {
                    *found = Some(level(ContactLevel::Detected));
                }
                Some(reading) if reading.level == ContactLevel::Scanned => {
                    *reading = level(ContactLevel::Identified);
                }
                _ => {}
            }
        }
        0
    }
}

/// The crafts that are the farthest away have full detail.
struct Far;

impl DetailChange for Far {
    fn change(&self, crafts: &[DetailLook], ranks: &mut [f32], _: usize) -> usize {
        for (craft, rank) in crafts.iter().zip(ranks) {
            *rank = 1.0e9 - craft.far_m;
        }
        0
    }
}

/// Jumps take twice as long, every lane has a trap, engines charge in half of the time and fly
/// half as fast, and everybody may land.
struct Slow;

impl TravelChange for Slow {
    fn change(&self, ask: &TravelAsk<'_>, answer: &mut TravelAnswer) {
        match ask.what {
            TravelQuestion::Jump => {
                answer.charge_ms *= 2;
                answer.way_ms *= 2;
                answer.stages = 4;
            }
            TravelQuestion::Stage { nth: 2, .. } if ask.lane != InternId::NONE => {
                answer.refusal = Some(Refusal::NotNow);
            }
            TravelQuestion::Charge => answer.charge_ms /= 2,
            TravelQuestion::Cruise => answer.number *= 0.5,
            TravelQuestion::Arrive => answer.number *= 2.0,
            TravelQuestion::Wait { ships } if ships > 0 => answer.refusal = Some(Refusal::NotNow),
            TravelQuestion::Land => {
                answer.refusal = None;
                answer.charge_ms = 9_000;
            }
            TravelQuestion::Launch => answer.charge_ms += 1_000,
            _ => {}
        }
    }
}

/// How many times as much everything costs at `galaxy_ms`.
fn dearer(galaxy_ms: u64) -> u32 {
    1 + (galaxy_ms / HOUR_MS % 3) as u32
}

/// Everything costs once, twice or three times as much, and that changes every hour. A trader
/// goes to the place with the highest number and takes a little of the first good along.
struct Hourly;

impl EconomyChange for Hourly {
    fn prices(&self, goods: &[GoodAsk], prices: &mut [u32]) {
        for (good, price) in goods.iter().zip(prices) {
            *price *= dearer(good.galaxy_ms);
        }
    }

    fn deal(&self, trader: &Trader<'_>, deal: &mut Option<Deal>) {
        let to = trader.others.iter().map(|offer| offer.at).max();
        let good = trader.here.iter().find(|shelf| shelf.stock >= 1.0);
        let good = good.filter(|_| trader.cargo.is_none());
        *deal = to.map(|to| Deal {
            to,
            buys: good.map(|shelf| (shelf.good, trader.hold.min(BUYS))),
        });
    }
}

/// `count` couriers with the usual values of a group in everything else.
fn couriers(pilot: &str, count: u8) -> EncounterGroup {
    EncounterGroup {
        ship: COURIER.to_string(),
        pilot: format!("kjk.vehicles:pilot/{pilot}"),
        count,
        side: EncounterSide::Enemy,
        formation: "kjk.vehicles:formation/arrowhead".to_string(),
        at_m: [2_000.0, 0.0, 0.0],
        facing_deg: 180.0,
        after_s: 0.0,
        hull: [1.0, 1.0],
        adrift: 0,
        faction: None,
        attacks: None,
        docked_at: None,
    }
}

/// Nobody is there at the first visit, a duel at the second one, and a raider with a few couriers
/// at the third one.
struct Visitors;

impl EncounterChange for Visitors {
    fn change(&self, visit: &Visit<'_>, groups: &mut Option<Groups>) {
        let raiders = EncounterGroup {
            at_m: [1_500.0, 0.0, 200.0],
            // Both groups come at the same time, because one attacks the other.
            after_s: 5.0,
            hull: [1.0, 0.5],
            faction: Some(1),
            attacks: Some("group_01".to_string()),
            ..couriers("raider", 2)
        };
        let others = EncounterGroup {
            side: EncounterSide::Ally,
            after_s: 5.0,
            ..couriers("regular", 1 + (visit.seed % 3) as u8)
        };
        match visit.times {
            0 => *groups = None,
            1 => {
                let duel = visit.vehicles.encounter(id(DUEL));
                *groups = duel.map(|duel| duel.record.groups.clone());
            }
            2 => {
                let both = [("group_00", raiders), ("group_01", others)];
                let named = both.map(|(name, group)| (name.to_string(), group));
                *groups = Some(named.into());
            }
            _ => {}
        }
    }
}

/// Twelve star systems in a row through each sector.
struct Spiral;

impl SystemGenerator for Spiral {
    fn id(&self) -> &'static str {
        SPIRAL
    }

    fn version(&self) -> u32 {
        1
    }

    fn sector(&self, galaxy: &str, seed: u32, sector: [i32; 3]) -> Vec<GeneratedRecord> {
        let [x, y, z] = sector;
        let system = |nth: i64| {
            let step = SECTOR_KM / 20 * (nth + 1);
            let at = sector.map(|part| i64::from(part) * SECTOR_KM + step);
            let star = format!("{MOD}:body/s_{x}_{y}_{z}_{nth}");
            [
                GeneratedRecord {
                    id: format!("{MOD}:system/s_{x}_{y}_{z}_{nth}"),
                    fields: json!({
                        "name": format!("S {nth}"), "galaxy": galaxy, "galaxy_km": at,
                        "stars": [star],
                    }),
                },
                GeneratedRecord {
                    id: star,
                    fields: json!({
                        "name": format!("Sun {nth}"), "kind": "star",
                        "radius_km": 500_000 + seed, "space_radius_km": 7_000_000,
                    }),
                },
            ]
        };
        (0..SYSTEMS).flat_map(system).collect()
    }
}

/// Whether what a check found is right, and a sentence about it. The sentence of a native rule
/// and that of the same rule in a module are the same.
type Said = Result<(bool, String), String>;

fn short(hash: &[u8]) -> String {
    hash[..4].iter().map(|byte| format!("{byte:02x}")).collect()
}

/// What the ship of the player finds. A courier usually sees another one from 8,000 m, and it
/// scans ships that are close.
pub(crate) fn sees(own: &Rules, how: How) -> Said {
    let mut fight = Fight::among_vehicles(own.vehicles.clone())?;
    let bike = own.vehicles.vehicle(id(BIKE)).ok_or("no bike")?;
    let reach = 8_000.0 * bike.record.signature;
    let places = [
        (COURIER, [0.0, 11_000.0, 0.0]),
        (COURIER, [0.0, 13_000.0, 500.0]),
        (COURIER, [600.0, 0.0, 0.0]),
        (BIKE, [0.0, 0.0, reach * 1.3]),
        (BIKE, [0.0, -200.0, 0.0]),
    ];
    let mut ids = Vec::new();
    for (vehicle, at) in places {
        ids.push(fight.target(vehicle, at, 0.0, [0.0; 3])?);
    }
    fight.wait(12.0);
    let mut levels = Vec::new();
    for craft in ids {
        let contact: Option<SensorContact> = known_of(&mut fight, craft)?;
        levels.push(contact.map(|contact| contact.level));
    }
    let [seen, scanned] = [ContactLevel::Detected, ContactLevel::Scanned].map(Some);
    let identified = Some(ContactLevel::Identified);
    let wanted = match how {
        How::Not => [None, None, scanned, None, scanned],
        How::Modifies => [seen, None, identified, seen, identified],
        How::Claims => [None, None, scanned, seen, identified],
    };
    let hash = fight.drive.snapshot()?.hash();
    Ok((
        levels == wanted,
        format!(
            "couriers at 11, 13 and 0.6 km and bikes at {:.1} and 0.2 km are {levels:?} ({})",
            reach * 1.3 / 1_000.0,
            short(&hash.0)
        ),
    ))
}

/// The ships far away from the player have full detail in a large battle, and those near the
/// player do not.
pub(crate) fn details(own: &Rules) -> Said {
    let mut fight = Fight::among_vehicles(own.vehicles.clone())?;
    fewer(&mut fight)?;
    line_up(&mut fight, 80, FAR_M)?;
    skirmish(&mut fight)?;
    let shots = watch(&mut fight, 25)?;
    let of =
        |count: u8| [&shots.near, &shots.far].map(|shots| shots.get(&count).copied().unwrap_or(0));
    let ([near, far], [near_volleys, _]) = (of(1), of(VOLLEY));
    let hash = fight.drive.snapshot()?.hash();
    Ok((
        near_volleys >= 10 && near == 0 && far >= 10,
        format!("{shots:?} ({})", short(&hash.0)),
    ))
}

/// What the travel rules answer about one ship.
#[derive(Debug, Clone, PartialEq)]
struct Travels {
    jump: Result<JumpPlan, Refusal>,
    /// Whether the ship goes on at each of four stages.
    goes_on: [bool; 4],
    charge_ms: u32,
    cruise_m_s: Option<f64>,
    arrives_m: f64,
    /// Whether it waits when nobody is there, and when one ship is.
    waits: [bool; 2],
    lands: Result<u32, Refusal>,
    launch_ms: u32,
}

impl Travels {
    fn of(own: &Rules) -> Result<Self, String> {
        let catalog = &own.universe;
        let (ship, system) = (id(COURIER), id(HALVANE));
        let rules = catalog.travel_in(system).ok_or("no travel rules")?;
        // Far away from every body of the star system.
        let at_mm = [3_000_000_000_000_000, 0, 0];
        let galaxy_ms = 5 * HOUR_MS;
        let jump = Departure {
            catalog,
            ship,
            galaxy_ms,
            from: Spot::In { system, at_mm },
            to: id(ORRIN),
            drive: 1.0,
        };
        let cruising = Cruising {
            catalog,
            ship,
            galaxy_ms,
            system,
            at_mm,
            target: None,
        };
        let arrival = |ships_there| Arrival {
            catalog,
            ship,
            galaxy_ms,
            at: id(ORRIN),
            ships_there,
            most_ships: 300,
        };
        let mut rng = SimRng::new(1, 1);
        let goes_on = [1, 2, 3, 4].map(|nth| rules.goes_on(&Stage { jump, nth, of: 4 }, &mut rng));
        Ok(Self {
            jump: rules.plans(&jump),
            goes_on,
            charge_ms: rules.cruise_charge_ms(&cruising),
            cruise_m_s: rules.cruise_m_s(&cruising),
            arrives_m: rules.arrives_m(&arrival(0)),
            waits: [0, 1].map(|ships| rules.waits(&arrival(ships))),
            lands: rules.lands(&cruising, id(WAYSTATION)),
            launch_ms: rules.launch_ms(&arrival(0)),
        })
    }

    /// What the rules of the mod make of these answers. A mod that claims the lane decides only
    /// about the jump.
    fn changed(self, how: How) -> Self {
        let jump = Self {
            jump: self.jump.map(|plan| JumpPlan {
                charge_ms: plan.charge_ms * 2,
                jump_ms: plan.jump_ms * 2,
                stages: 4,
            }),
            goes_on: [true, false, true, true],
            ..self
        };
        match how {
            How::Not => self,
            How::Claims => jump,
            How::Modifies => Self {
                charge_ms: self.charge_ms / 2,
                cruise_m_s: self.cruise_m_s.map(|speed| speed * 0.5),
                arrives_m: self.arrives_m * 2.0,
                waits: [false, true],
                lands: Ok(9_000),
                launch_ms: self.launch_ms + 1_000,
                ..jump
            },
        }
    }
}

/// All answers about travel, and a jump that ends in the trap.
pub(crate) fn travels(own: &Rules, how: How) -> Said {
    let plain = Travels::of(&Rules::native(How::Not)?)?;
    let found = Travels::of(own)?;
    let wanted = plain.clone().changed(how);
    if found != wanted {
        return Ok((false, format!("{found:?} and not {wanted:?}")));
    }
    let catalogs = (own.vehicles.clone(), own.universe.clone());
    let mut trip = Trip::in_traffic(catalogs, WAYSTATION, [200_000_000.0, 0.0, 0.0])?;
    trip.goes(Goal::Jump(id(ORRIN)))?;
    trip.until_told(30.0, TravelStep::Entered(id(ORRIN)))?;
    trip.until_told(600.0, TravelStep::Interdicted(Some(id(LANE))))?;
    let at = |of: fn(&TravelStep) -> bool| {
        let step = trip.told.iter().find(|(_, step)| of(step));
        step.map(|(at, _)| *at).ok_or("a step is missing")
    };
    let charged_s = at(|step| matches!(step, TravelStep::Entered(_)))?
        - at(|step| matches!(step, TravelStep::Charging(_)))?;
    let plan = found.jump.map_err(|why| format!("no jump: {why:?}"))?;
    trip.fly(Command::default(), 1.0)?;
    Ok((
        (charged_s - plan.charge_ms as f32 / 1_000.0).abs() < 0.02 && trip.travel()?.is_none(),
        format!(
            "{found:?}. The ship charged for {charged_s:.2} s, and the steps of its jump were {:?} ({})",
            trip.told,
            short(&trip.hash.0)
        ),
    ))
}

/// What the traders of the mod did in six hours.
struct Trade {
    /// The prices that are not those that they should be.
    wrong: String,
    trips: usize,
    /// How many of the trips went to another place than that of the mod's rule.
    strays: usize,
    /// How often a trader bought something, and the most units that one bought.
    bought: usize,
    most: u32,
    hash: String,
}

impl Trade {
    fn said(&self) -> String {
        format!(
            "{}Traders left {} times, {} times for another place than that of the mod, and bought at most {} units in {} deals ({})",
            self.wrong, self.trips, self.strays, self.most, self.bought, self.hash
        )
    }
}

fn trade(own: &Rules, how: How) -> Result<Trade, String> {
    let universe = Arc::new(own.universe.clone());
    let skies = Skies {
        catalog: &universe,
        vehicles: &own.vehicles,
        at_war: &attacks,
        seed: 77,
        fights: sim::fight_rules(&rules::RuleBook::defaults()),
    };
    let (mut traffic, mut next) = (Traffic::default(), 1);
    traffic.touch(skies, id(HALVANE), 0, &mut || {
        next += 1;
        Some(UniverseId(next))
    });
    let mut wrong = String::new();
    let mut told = Vec::new();
    for hour in 0..6 {
        told.extend(traffic.catch_up_to(skies, hour * HOUR_MS + 60_000));
        for market in universe.markets() {
            for shelf in traffic.shelves(&universe, market.at) {
                let usual = universe
                    .good(shelf.good)
                    .map_or(0, |good| good.record.price);
                let is_changed = how == How::Modifies || shelf.good == id(ORE);
                let times = if is_changed {
                    dearer(hour * HOUR_MS)
                } else {
                    1
                };
                if shelf.price != usual * times {
                    let _ = write!(wrong, "{} in hour {hour} instead of {usual}. ", shelf.price);
                }
            }
        }
    }
    let (mut trips, mut strays, mut bought, mut most) = (0, 0, 0, 0);
    for event in &told {
        match event.what {
            TrafficStep::Left { from, to } => {
                // Each group has places of its own, and the mod picks one of these.
                let fleet = traffic.fleet(event.fleet).ok_or("a group is gone")?;
                let work = universe
                    .traffic_of(fleet.of)
                    .ok_or("a group has no record")?;
                let others = work.places.iter().filter(|at| **at != from);
                trips += 1;
                strays += usize::from(others.max() != Some(&to));
            }
            TrafficStep::Traded {
                units, sold: false, ..
            } => {
                bought += 1;
                most = most.max(units);
            }
            _ => {}
        }
    }
    let mut bytes = Writer::default();
    traffic.encode(&mut bytes);
    Ok(Trade {
        wrong,
        trips,
        strays,
        bought,
        most,
        hash: short(blake3::hash(&bytes.0).as_bytes()),
    })
}

/// The goods cost what the mod says, and its traders do what it says.
pub(crate) fn trades(own: &Rules, how: How) -> Said {
    let found = trade(own, how)?;
    let is_right = match how {
        How::Modifies => found.strays == 0 && found.bought > 0 && found.most <= BUYS,
        // The deals of the traders are not about ore alone, so they stay those of kjk.
        _ => found.strays > 0 && found.most > BUYS,
    };
    Ok((
        is_right && found.trips > 200 && found.wrong.is_empty(),
        found.said(),
    ))
}

/// Whether the traders do what kjk decides, because the answers of the mod about them are wrong.
#[cfg(feature = "mods")]
pub(crate) fn keeps(own: &Rules) -> Said {
    let found = trade(own, How::Modifies)?;
    let is_right = found.strays > 0 && found.trips > 200 && found.wrong.is_empty();
    Ok((is_right, found.said()))
}

/// Who is at the wreck at each visit.
pub(crate) fn meets(own: &Rules) -> Said {
    let poi = own.universe.poi(id(WRECK)).ok_or("there is no wreck")?;
    let visits = [0, 1, 2, 4].map(|times| {
        let visit = Visit {
            catalog: &own.universe,
            vehicles: &own.vehicles,
            poi,
            galaxy_ms: HOUR_MS,
            times,
            seed: 7,
        };
        own.universe.encounters().create(&visit)
    });
    let ships = visits.each_ref().map(|groups| {
        let groups = groups.iter().flatten();
        groups.map(|(_, group)| u32::from(group.count)).sum::<u32>()
    });
    Ok((ships == [0, 1, 4, 0], format!("{visits:?}")))
}

/// The star systems of the sectors that somebody was in.
pub(crate) fn makes(own: &Rules) -> Said {
    let made = |of: &UniverseCatalog| {
        let systems = of.systems().filter(|system| {
            let galaxy = system.record.galaxy.as_deref();
            galaxy == Some(GALAXY)
        });
        systems.cloned().collect::<Vec<_>>()
    };
    let native = Rules::native(How::Modifies)?;
    let (found, wanted) = (made(&own.universe), made(&native.universe));
    let mut counts = [0; 2];
    for system in &found {
        let sector = sector_of(system.record.galaxy_km);
        let nth = SECTORS.iter().position(|own| *own == sector);
        counts[nth.ok_or("a system is outside of the sectors")?] += 1;
    }
    let sun = id("mechanic:body/s_-2_1_3_11");
    let sun = own.universe.body(sun).ok_or("the last system has no sun")?;
    Ok((
        found == wanted && counts == [SYSTEMS; 2] && sun.record.radius_km == 500_005.0,
        format!(
            "{} star systems in {} sectors, and the last one is {:?} at {:?} km",
            found.len(),
            SECTORS.len(),
            found.last().map(|system| &system.name),
            found.last().map(|system| system.record.galaxy_km)
        ),
    ))
}

/// Everything above for a mod that changes what kjk decides.
#[cfg(feature = "mods")]
pub(crate) fn all(own: &Rules) -> Result<[(bool, String); 6], String> {
    let how = How::Modifies;
    Ok([
        sees(own, how)?,
        details(own)?,
        travels(own, how)?,
        trades(own, how)?,
        meets(own)?,
        makes(own)?,
    ])
}

/// The same for a mod that has only claims. The two last things need no claim of a mod.
pub(crate) fn claims(own: &Rules) -> Said {
    let how = How::Claims;
    let found = [sees(own, how)?, travels(own, how)?, trades(own, how)?];
    let is_right = found.iter().all(|(is_right, _)| *is_right);
    let said = found.map(|(is_right, said)| format!("{is_right}: {said}"));
    Ok((is_right, said.join(". ")))
}

/// Adds or multiplies the number of an answer.
struct Sum {
    plus: f64,
    times: f64,
}

impl TravelChange for Sum {
    fn change(&self, ask: &TravelAsk<'_>, answer: &mut TravelAnswer) {
        if ask.what == TravelQuestion::Arrive {
            answer.number = answer.number * self.times + self.plus;
        }
    }
}

/// Mods that want the same decision: what works together, in which order, and what is refused.
fn together() -> Result<String, String> {
    let sum = |by: &str, way: Way, times: f64, plus: f64| Provided::<dyn TravelChange> {
        by: by.to_string(),
        ..native(Arc::new(Sum { plus, times }), way)
    };
    let claims = |of: &[&str]| Way::Claim(of.iter().map(|name| id(name)).collect());
    let arrives = |changes: Vec<Provided<dyn TravelChange>>| -> Result<f64, String> {
        let mut engine = EngineBuilder::new();
        space_builtin::register(&mut engine).map_err(|error| error.to_string())?;
        let mut space = SpacePlugins::of(&engine.build());
        for change in changes {
            (space.travels.add_change(change)).map_err(|error| error.to_string())?;
        }
        let own = parse_record_toml(&text(false), "rules.rec.toml")?;
        let models = vehicle_builtin::models();
        let own = Rules::of((&models, &space), &[(MOD.to_string(), own)])?;
        Ok(Travels::of(&own)?.arrives_m)
    };
    // The one that replaces comes first, and the one that modifies last, however they are loaded.
    let number = arrives(vec![
        sum("a", Way::Modify, 10.0, 0.0),
        sum("b", claims(&[ORRIN]), 1.0, 5.0),
        sum("c", claims(&[HALVANE]), 0.0, 0.0),
        sum("d", Way::Replace, 0.0, 100.0),
        sum("e", Way::Modify, 1.0, 1.0),
    ])?;
    // A number that is not possible does not count.
    let unsound = arrives(vec![
        sum("a", Way::Replace, 0.0, 100.0),
        sum("b", Way::Modify, 1.0, -200.0),
        sum("c", Way::Modify, 2.0, 0.0),
    ])?;
    let refused = |changes| arrives(changes).err().unwrap_or_else(String::new);
    let both = refused(vec![
        sum("first", Way::Replace, 1.0, 0.0),
        sum("other", Way::Replace, 1.0, 0.0),
    ]);
    let same = refused(vec![
        sum("first", claims(&[ORRIN, HALVANE]), 1.0, 0.0),
        sum("other", claims(&[LANE, ORRIN]), 1.0, 0.0),
    ]);
    let names_both = |why: &String| why.contains("`first`") && why.contains("`other`");
    check(
        number == 1_051.0 && unsound == 200.0 && names_both(&both) && names_both(&same),
        format!(
            "five mods together give {number}, and {unsound} remains of a wrong answer. Two that replace: {both}. Two that claim the same: {same}"
        ),
    )
}

pub fn probes() -> Checks {
    let run = |what: fn(&Rules) -> Said| {
        let own = Rules::native(How::Modifies)?;
        what(&own).and_then(|(is_right, said)| check(is_right, said))
    };
    vec![
        (
            "a mod changes what sensors find",
            run(|own| sees(own, How::Modifies)),
        ),
        (
            "sensors without the mod",
            Rules::native(How::Not)
                .and_then(|own| sees(&own, How::Not))
                .and_then(|(is_right, said)| check(is_right, said)),
        ),
        ("a mod decides who has full detail", run(details)),
        (
            "a mod changes how ships travel",
            run(|own| travels(own, How::Modifies)),
        ),
        (
            "a mod changes prices and trade",
            run(|own| trades(own, How::Modifies)),
        ),
        ("a mod decides who is at a place", run(meets)),
        ("a mod makes star systems", run(makes)),
        (
            "a mod decides only about what it claims",
            Rules::native(How::Claims)
                .and_then(|own| claims(&own))
                .and_then(|(is_right, said)| check(is_right, said)),
        ),
        ("several mods and one decision", together()),
    ]
}
