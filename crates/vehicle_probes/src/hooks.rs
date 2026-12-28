//! Checks of the functions of mods for parts of vehicles, and of what mods change about the
//! numbers of a vehicle.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use collision::BoxWorld;
use record::parse_record_toml;
use sim::hooks::{Hooks, ModHooks};
use sim::probe::{Checks, check};
use sim_core::campaign::Request;
use sim_core::cold_cx::ColdCx;
use sim_core::craft::{
    CraftRequest, MOST_FUEL_OF_CRAFTS, MOST_PARTS_OF_CALL, ModHook, PartHook, PartRow, Stat,
    hook_number, part_state,
};
use sim_core::events::{fact, topics};
use sim_core::{InternId, SimId};
use sim_world::craft::{CraftBody, CraftStats, CraftSystems, StatEffect, vehicle_buttons};
use vehicle_api::{HookDef, VehicleCatalog};

use crate::docks::level_of;
use crate::guns::Fight;
use crate::parts::change_of;
use crate::{Drive, TICK_MS, TICKS_A_SECOND, goes_on_in, holding};

const MOD: &str = "probe.parts";
const SHIP: &str = "probe.parts:vehicle/tender";
/// How often a part of the check has its turn, in milliseconds.
const EVERY_MS: u32 = 200;
/// The effect of the part lasts half a second, and the part rests for a second.
const LASTS_MS: u32 = 500;

/// A small ship with a part whose function belongs to the mod of the check.
const RECORDS: &str = r#"
schema = 1

[[records]]
record = "probe.parts:part/field"
[records.fields]
name = "Field"
kind = "utility"
hook = "probe.parts:field"
[records.fields.active]
effect = "hook"
slot = "special"
duration_ms = 500
cooldown_ms = 1000

[[records]]
record = "probe.parts:vehicle/tender"
[records.fields]
name = "Tender"
mass_kg = 5000
hull = [{ at = [0.0, 0.0, 0.0], half = [3.0, 1.5, 1.0] }]
hull_points = 500
sensors_m = 4000
tuning = { vacuum = "kjk.vehicles:handling/courier_space" }
[records.fields.seats.pilot]
kind = "pilot"
at = [0.0, 0.0, 0.5]
channels = ["flight", "systems"]
[records.fields.hardpoints.field]
kinds = ["utility"]
size = 1
at = [0.0, 0.0, 0.0]
[records.fields.loadout]
field = "probe.parts:part/field"
"#;

/// What the mod of the check asks for in each turn of a part.
type Asks = Arc<Mutex<Vec<CraftRequest>>>;
/// The calls of the mod of the check, each with its tick and its parts.
type Calls = Arc<Mutex<Vec<(u64, Vec<PartRow>)>>>;

/// A mod that notes when its function is called, and asks for what the check wants.
#[derive(Clone, Default)]
struct Field {
    calls: Calls,
    asks: Asks,
    /// The fuel that each call uses.
    costs: Arc<AtomicU64>,
}

impl PartHook for Field {
    fn on_parts(&self, parts: &[PartRow], cx: &mut ColdCx<'_>) -> Result<(), String> {
        let mut calls = self.calls.lock().unwrap_or_else(PoisonError::into_inner);
        calls.push((cx.moment().tick, parts.to_vec()));
        let asks = self.asks.lock().unwrap_or_else(PoisonError::into_inner);
        for request in asks.iter() {
            cx.request(Request::Craft(*request))?;
        }
        cx.use_fuel(self.costs.load(Ordering::Relaxed));
        Ok(())
    }
}

impl ModHooks for Field {
    fn hooks(&self) -> Hooks {
        let mut hooks = Hooks::default();
        hooks.mod_ids.insert(0, MOD.to_string());
        hooks.craft_parts.push(ModHook {
            mod_index: 0,
            mod_id: MOD.to_string(),
            hook: Arc::new(self.clone()),
        });
        hooks
    }

    fn digest(&self) -> [u8; 32] {
        [0xF1; 32]
    }
}

impl Field {
    fn taken(&self) -> Vec<(u64, Vec<PartRow>)> {
        std::mem::take(&mut self.calls.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn asks_for(&self, requests: Vec<CraftRequest>) {
        *self.asks.lock().unwrap_or_else(PoisonError::into_inner) = requests;
    }

    /// The player in the pilot's seat of the ship with the part.
    fn flight(&self, every_ms: u32) -> Result<Fight, String> {
        let level = level_of("void", BoxWorld::new(), &Arc::new(catalog(every_ms)?));
        let level = level.with_mods(Some(Arc::new(self.clone())));
        let drive = Drive::in_level(level, true)?;
        let mut drive = drive.parked(SHIP, [0.0, 3.0, 0.0], true)?;
        drive.enter(0);
        drive.seated(0)?;
        Ok(Fight { drive })
    }
}

fn catalog(every_ms: u32) -> Result<VehicleCatalog, String> {
    let mut models = vehicle_builtin::models();
    let hook = HookDef::new(MOD, "field", every_ms);
    models.add_part_hook(hook).map_err(|why| why.to_string())?;
    let own = parse_record_toml(RECORDS, "parts.rec.toml")?;
    let records = vehicle_builtin::records()?.with(&[(MOD.to_string(), own)])?;
    vehicle_builtin::catalog(&records, &models).map_err(|why| record::list_problems(&why))
}

/// A part has its turn as often as the mod says, and one more when its effect begins or ends.
fn turns() -> Result<String, String> {
    let field = Field::default();
    let mut fight = field.flight(EVERY_MS)?;
    let craft = fight.drive.craft.0;
    let player = fight.drive.player().0;
    field.taken();
    let from = fight.drive.tick;
    let press = holding(sim::Command::default(), vehicle_buttons::SPECIAL);
    fight.drive.step(press, None);
    fight.wait(1.0);
    let calls = field.taken();
    let rows: Vec<(u64, PartRow)> = (calls.iter())
        .flat_map(|(tick, rows)| rows.iter().map(|row| (*tick, *row)))
        .collect();
    let period = u64::from(EVERY_MS / TICK_MS);
    let regular: Vec<u64> = (rows.iter())
        .filter(|(_, row)| row.since_ms > 0)
        .map(|(tick, _)| *tick)
        .collect();
    let when = |bit: u32| {
        let of = rows.iter().filter(move |(_, row)| row.is(bit));
        of.map(|(tick, _)| (*tick - from) * u64::from(TICK_MS))
            .collect::<Vec<_>>()
    };
    let (began, ended) = (when(part_state::BEGAN), when(part_state::ENDED));
    let active = when(part_state::ACTIVE);
    let is_right = regular.windows(2).all(|two| two[1] - two[0] == period)
        && regular.len() == 5
        && began == [u64::from(TICK_MS)]
        && ended == [u64::from((LASTS_MS.div_ceil(TICK_MS) + 1) * TICK_MS)]
        && active.iter().all(|ms| (began[0]..ended[0]).contains(ms))
        && rows.iter().all(|(_, row)| {
            row.craft == craft
                && row.pilot == player
                && row.hook == hook_number("field")
                && row.part == InternId::of("probe.parts:part/field").0
                && row.is(part_state::WORKS)
        });
    check(
        is_right,
        format!(
            "{} regular turns in a second, the effect began after {began:?} ms and ended after {ended:?} ms, and it lasted in the turns at {active:?} ms",
            regular.len()
        ),
    )
}

/// The numbers of a craft that mods can change.
#[derive(Debug, Clone, PartialEq)]
struct Sheet {
    stats: CraftStats,
    shield: f32,
    recharge: f32,
    sensors: f32,
    signature: f32,
    jump: f32,
    spread: f32,
}

impl Sheet {
    fn of(catalog: &VehicleCatalog, body: &CraftBody, systems: &CraftSystems) -> Option<Self> {
        let rules = sim::part_rules(&rules::RuleBook::defaults());
        let vehicle = catalog.vehicle(body.class)?;
        let supply = catalog.supply(systems, &rules);
        let senses = catalog.senses(vehicle, Some((systems, &supply)), &rules);
        let shield = catalog.shield(systems, &rules);
        Some(Self {
            stats: catalog.stats(body, Some(systems), Default::default(), &rules)?,
            shield: shield.points as f32,
            recharge: shield.recharge_per_s as f32,
            sensors: senses.sensors_m,
            signature: senses.signature,
            jump: catalog.jump_time(systems, &rules)?,
            spread: catalog.spread(systems, &supply, &rules),
        })
    }

    /// The number `stat` of the craft. The two that stand for several give the first of them.
    fn get(&self, stat: Stat) -> f32 {
        let place = |all: &[Stat]| all.iter().position(|own| *own == stat);
        match stat {
            Stat::Mass => self.stats.mass_kg,
            Stat::TopSpeed => self.stats.top_speed,
            Stat::BoostSpeed => self.stats.boost_speed,
            Stat::Shield => self.shield,
            Stat::ShieldRecharge => self.recharge,
            Stat::Sensors => self.sensors,
            Stat::Signature => self.signature,
            Stat::JumpTime => self.jump,
            Stat::Spread => self.spread,
            Stat::Thrust => self.stats.thrust[0],
            Stat::Turn => self.stats.turn[0],
            _ => match (place(&Stat::OF_THRUST), place(&Stat::OF_TURN)) {
                (Some(at), _) => self.stats.thrust[at],
                (_, Some(at)) => self.stats.turn[at],
                _ => f32::NAN,
            },
        }
    }
}

fn effect(key: u32, stat: Stat, by: i16) -> StatEffect {
    StatEffect {
        of: InternId::of(MOD),
        key,
        stat,
        by,
        until_ms: 1_000,
    }
}

/// Each number of a vehicle changes by the thousandths that a mod asked for, and no other number
/// does. The effects of several keys add up.
fn numbers() -> Result<String, String> {
    let catalog = crate::vehicles()?;
    let fitted = catalog
        .named(InternId::of(crate::COURIER))
        .ok_or("no courier")?;
    let craft = catalog.craft_with(
        fitted,
        sim_world::craft::RigidState::default(),
        sim_core::Medium::Vacuum,
        sim_core::PartInstanceId::default,
    );
    let body = craft.body.ok_or("the courier has no body")?;
    let plain = craft.systems.ok_or("the courier has no parts")?;
    let sheet = |systems: &CraftSystems| Sheet::of(&catalog, &body, systems);
    let before = sheet(&plain).ok_or("the courier has no numbers")?;
    let mut wrong = Vec::new();
    for stat in Stat::ALL {
        let mut systems = plain.clone();
        systems.tune(effect(1, stat, -300));
        systems.tune(effect(2, stat, 100));
        // This one takes the place of the first.
        systems.tune(effect(1, stat, -400));
        let after = sheet(&systems).ok_or("a number is missing")?;
        for other in Stat::ALL
            .into_iter()
            .filter(|other| !matches!(other, Stat::Thrust | Stat::Turn))
        {
            // A lighter ship does not speed up faster by itself: the numbers of a record hold for
            // its usual mass.
            let part = if stat.covers(other) { 0.7 } else { 1.0 };
            let (old, new) = (before.get(other), after.get(other));
            let share = new / old;
            let is_same_mass = stat == Stat::Mass && Stat::OF_THRUST.contains(&other);
            if (share - part).abs() > 0.02 && !is_same_mass {
                wrong.push(format!(
                    "{} changed {} by {share:.3}",
                    stat.name(),
                    other.name()
                ));
            }
        }
        systems.end_effects(1_000);
        if systems != plain {
            wrong.push(format!("the change of {} stayed", stat.name()));
        }
    }
    check(
        wrong.is_empty(),
        match wrong.is_empty() {
            true => format!("{} numbers change alone, and end in time", Stat::ALL.len()),
            false => wrong.join(", "),
        },
    )
}

/// A mod changes a ship through the running game. The change lasts as long as it said, a wrong
/// ship is told to the mod, and a loaded game and a predicting player have the same.
fn changes() -> Result<String, String> {
    let field = Field::default();
    let mut fight = field.flight(EVERY_MS)?;
    let craft = fight.drive.craft;
    let tune = |craft: SimId, by: i32, for_ms: u32| CraftRequest::Tune {
        craft,
        key: 1,
        stat: Stat::TopSpeed,
        by,
        for_ms,
    };
    let top = |fight: &mut Fight| -> Result<f32, String> {
        let stats = fight
            .drive
            .state()?
            .stats
            .ok_or("the ship has no numbers")?;
        Ok(stats.top_speed)
    };
    let before = top(&mut fight)?;
    // A turn comes every 200 ms, so a change of 100 ms ends before the next one.
    field.asks_for(vec![tune(craft, 500, 100)]);
    let mut speeds = Vec::new();
    for _ in 0..TICKS_A_SECOND {
        fight.wait(TICK_MS as f32 / 1_000.0);
        speeds.push(top(&mut fight)? > before * 1.4);
    }
    // How long each change held. The last one can go on after the second is over.
    let runs = speeds.chunk_by(|a, b| a == b);
    let mut held: Vec<usize> = runs.filter(|run| run[0]).map(<[bool]>::len).collect();
    if speeds.last() == Some(&true) {
        held.pop();
    }
    field.asks_for(vec![
        tune(craft, 500, 60_000),
        tune(SimId(0x3fff_0000), 500, 100),
    ]);
    fight.drive.universe.keep_mod_events(true);
    fight.wait(0.3);
    let after = top(&mut fight)?;
    let refused: Vec<String> = (fight.drive.universe.take_mod_events().iter())
        .filter(|event| event.topic == topics::CHANGE_REFUSED)
        .filter_map(|event| fact(&event.payload, "reason").map(str::to_string))
        .collect();
    let said = goes_on_in(&mut fight.drive, crate::ahead(1.0))?;
    let whole = 100 / TICK_MS as usize;
    check(
        held.len() >= 4
            && held.iter().all(|ticks| *ticks == whole)
            && (after / before - 1.5).abs() < 0.001
            && !refused.is_empty()
            && refused.iter().all(|reason| reason == "vehicle"),
        format!(
            "changes of 100 ms hold for {held:?} ticks. The ship then goes {after:.0} m/s instead of {before:.0}. A ship that is not there is refused because of its {}. After a load and in prediction it is {said}",
            refused.first().map_or("nothing", String::as_str)
        ),
    )
}

/// Many parts come in several calls of a tick. When the fuel of a tick is used up, the rest wait
/// for their next turn.
fn crowd() -> Result<String, String> {
    let field = Field::default();
    // Every part has a turn in every tick.
    let mut fight = field.flight(TICK_MS)?;
    let ships = 3 * MOST_PARTS_OF_CALL;
    for nth in 1..ships {
        let at = [(20 * (nth % 12)) as f32, (20 * (nth / 12)) as f32, 60.0];
        fight.target(SHIP, at, 0.0, [0.0; 3])?;
    }
    fight.wait(0.1);
    // How many parts each call of a tick gets, and how many turns are missed in it.
    let in_a_tick = |fight: &mut Fight| -> Result<(Vec<Vec<PartRow>>, u64), String> {
        let missed = |fight: &mut Fight| -> Result<u64, String> {
            let cell = fight.drive.universe.cell_mut(crate::CELL);
            let costs = cell.ok_or("no cell")?.sim().mod_costs();
            Ok(costs.iter().map(|cost| cost.vehicles.missed).sum())
        };
        let before = missed(fight)?;
        field.taken();
        fight.wait(TICK_MS as f32 / 1_000.0);
        let calls = field.taken().into_iter().map(|(_, rows)| rows);
        Ok((calls.collect(), missed(fight)? - before))
    };
    let (all, missed) = in_a_tick(&mut fight)?;
    // Two calls now use up the fuel of the tick.
    field
        .costs
        .store(MOST_FUEL_OF_CRAFTS / 2, Ordering::Relaxed);
    let (some, left_out) = in_a_tick(&mut fight)?;
    // Press the key of the last ship: its turn then comes first.
    let last = all.iter().flatten().map(|row| row.craft).max();
    let last = SimId(last.ok_or("no part had a turn")?);
    change_of(&mut fight, last, |systems| {
        for part in &mut systems.parts {
            part.wait_ms = (LASTS_MS + 1_000) as u16 + TICK_MS as u16;
        }
    })?;
    let (pressed, _) = in_a_tick(&mut fight)?;
    let first = pressed.first().and_then(|rows| rows.first());
    let first = first.ok_or("no part had a turn")?;
    let sizes = |calls: &[Vec<PartRow>]| calls.iter().map(Vec::len).collect::<Vec<_>>();
    check(
        sizes(&all) == [MOST_PARTS_OF_CALL; 3]
            && missed == 0
            && sizes(&some) == [MOST_PARTS_OF_CALL; 2]
            && left_out == MOST_PARTS_OF_CALL as u64
            && first.craft == last.0
            && first.is(part_state::BEGAN),
        format!(
            "with {ships} ships the calls of a tick have {:?} parts. When two calls use up the fuel they have {:?}, and {left_out} turns are left out. A part whose effect begins comes first",
            sizes(&all),
            sizes(&some)
        ),
    )
}

pub fn probes() -> Checks {
    vec![
        ("parts have their turns", turns()),
        ("each number of a vehicle changes alone", numbers()),
        ("a mod changes a ship", changes()),
        ("more parts than a call can have", crowd()),
    ]
}
