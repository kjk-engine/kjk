//! Runs the code of mods for a moment, so that `kjk mod check` can say which functions use more
//! than half of the fuel that one call may use. A later version of the module host can count more
//! fuel for the same work, so a mod needs that room. `kjk mod test` plays the same moment twice
//! and compares ([`played_twice`], [`played_again`]).
//!
//! The trials are short, and they do not know what a mod waits for. A function that does its
//! work only in a real game can use more there. The game writes the same words into its log then,
//! and the console command `mods costs` shows them.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use collision::BoxWorld;
use sim::combat::Sheet;
use sim::determinism::{pilot, proving_ground};
use sim::hooks::{Hooks, ModHooks as _};
use sim::module::{ObjectData, ObjectKind, Placement, Repute};
use sim::motion::AnimTable;
use sim::{Level, SimWorld, SnapshotHash, StepReason, TickInput, Universe, WorldConfig};
use sim_core::cold_cx::DeferredModEvent;
use sim_core::costs::{Heavy, heavy_calls, join_heavy};
use sim_core::events::{ENGINE, ENGINE_PRIORITY};
use sim_core::hooks::{ComponentSize, EntityKind};
use sim_core::prices::{MOST_ROWS_OF_CALL, PriceAsk, PriceRow};
use sim_core::universe::{CellFrame, CellKind, GravityField};
use sim_core::{CellId, CraftPos, DetQuat, InternId, Medium, PartInstanceId, SimId};
use sim_world::combat::sheet::factions;
use sim_world::craft::{CraftPilot, RigidState};
use vehicle_api::VehicleCatalog;

use crate::mod_campaign::{OF_SYSTEMS, TICK_MS, empty_area, no_scripts};
use crate::mod_hooks::ProfileMods;

/// The most vehicles that one trial has on each side.
const MOST_VEHICLES: usize = 8;
/// How long the vehicles of a trial fight.
const FIGHT_TICKS: u64 = 10 * 1_000 / TICK_MS as u64;
/// How far a vehicle is from its enemy at the beginning, and from the next pair, in metres.
const APART_M: f64 = 400.0;
/// A pilot of kjk, for a mod that has no pilot of its own.
const PILOT: &str = "kjk.vehicles:pilot/regular";

/// What the functions of each mod used at the most.
type ByMod = BTreeMap<String, Heavy>;

fn add(all: &mut ByMod, costs: Vec<sim::events::ModCost>) {
    for mut cost in costs {
        // `mod_campaign::tried` tells of the systems.
        (cost.heavy).retain(|function, _| !OF_SYSTEMS.contains(function));
        join_heavy(all.entry(cost.mod_id).or_default(), cost.heavy);
    }
}

fn warnings(all: &ByMod) -> Vec<String> {
    let of = |(id, heavy): (&String, &Heavy)| {
        let calls = heavy_calls(heavy).into_iter();
        calls
            .map(|text| format!("{id}: {text}"))
            .collect::<Vec<_>>()
    };
    all.iter().flat_map(of).collect()
}

/// Calls the functions of `mods` that hear events, that change prices and that work for
/// characters, in an empty area with one player. Each mod hears every event that it asks for once,
/// without the facts of the event. The player gets one row of each component for characters. A
/// store has as many goods as one call can have.
pub fn calls_tried(mods: &Arc<ProfileMods>) -> Result<Vec<String>, String> {
    let mut world = empty_area(mods)?;
    let mut input = TickInput::default();
    input.insert(sim::Seat(0), sim::Command::default());
    let mut tick = 1;
    let mut step = |world: &mut sim::SimWorld| {
        world.advance_only(tick, &input, TICK_MS, StepReason::Authority);
        tick += 1;
        tick
    };
    step(&mut world);
    let first = world.snapshot();
    let player = (first.body(sim::Seat(0)))
        .ok_or("The empty area has no player")?
        .id;

    let hooks = mods.hooks();
    give_components(&mut world, &hooks, player);
    step(&mut world);

    for topic in topics_of(&hooks) {
        let now = step(&mut world);
        tell(&mut world, now, player, topic);
    }
    step(&mut world);

    if !hooks.prices.is_empty() {
        let row = |nth: usize| PriceRow {
            template: format!("trial_{nth}"),
            cost: 100,
            count: 1,
            price: 100,
        };
        for is_buying in [true, false] {
            let ask = PriceAsk {
                store: player,
                trader: player,
                is_buying,
            };
            world.try_prices(ask, (0..MOST_ROWS_OF_CALL).map(row).collect());
        }
    }
    let mut all = ByMod::new();
    add(&mut all, world.mod_costs());
    Ok(warnings(&all))
}

/// Gives the character `player` one row of each component for characters. Every byte of it is 1.
fn give_components(world: &mut SimWorld, hooks: &Hooks, player: SimId) {
    let of_characters = hooks.components.iter().filter(|of| {
        let kinds = hooks.component_kinds.get(&(of.mod_index, of.local_index));
        kinds.is_none_or(|kinds| kinds.has(EntityKind::Character))
    });
    let tables = world.mod_components_mut();
    for of in of_characters {
        let bytes = match of.size {
            ComponentSize::Fixed(bytes) | ComponentSize::Variable(bytes) => usize::from(bytes),
        };
        if let Some(table) = tables.index_of(of.mod_index, of.local_index) {
            tables.set(table, player, vec![1; bytes]);
        }
    }
}

/// The topics of all events that the mods hear. `screen.*` becomes `screen.trial`.
fn topics_of(hooks: &Hooks) -> BTreeSet<String> {
    let topics = hooks.event_hooks.iter().map(|of| &of.topic_filter);
    topics.map(|topic| topic.replace('*', "trial")).collect()
}

/// Tells the mods an event of the game about the character `player`, without any facts.
fn tell(world: &mut SimWorld, tick: u64, player: SimId, topic: String) {
    world.deferred_mod_events_mut().push(DeferredModEvent {
        emitter_mod_index: ENGINE,
        emitter_priority: ENGINE_PRIORITY,
        sequence: 0,
        tick,
        cell: CellId::ROOT,
        actors: [Some(player), Some(player)],
        topic,
        payload: Vec::new(),
    });
}

/// How long a mod is played at least in [`played_twice`], in ticks.
const LEAST_PLAYED: u64 = 250;
/// How many ticks are between two events, or fewer when the mods hear many.
const EVENT_EVERY: u64 = 10;
/// How far the enemy stands from the player, in metres.
const ENEMY_M: f32 = 3.0;

/// A state as players see it, the same with what only the host has, and the state of the scripts
/// and the campaign.
type Hashes = [SnapshotHash; 3];

/// What a comparison of the same moment of play found out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Compared {
    /// How many ticks were played twice.
    pub ticks: u64,
    /// The state at the end of the first time ([`Hashes`]).
    pub hash: SnapshotHash,
    pub authority_hash: SnapshotHash,
    pub campaign_hash: SnapshotHash,
    /// The first tick after which the states are not equal.
    pub differs_at: Option<u64>,
    /// How many times the functions of the mods were called the second time, and how many of these
    /// calls failed. `last_fault` says why.
    pub calls: u64,
    pub faults: u64,
    /// How many of the calls that failed were for an event. The events of a trial have no facts,
    /// so such a call can also fail in a mod that is right.
    pub event_faults: u64,
    pub last_fault: Option<String>,
}

impl Compared {
    /// Whether the mod failed so that the comparison says nothing about it: a call that was not
    /// for an event failed, or no call at all succeeded. What a failed call did is undone, so the
    /// states are equal even when every call fails.
    pub fn has_failed(&self) -> bool {
        self.faults > self.event_faults || (self.faults > 0 && self.faults >= self.calls)
    }
}

/// A player and an enemy on the proving ground, with mods. Everything that happens there follows
/// from the number of the tick, so the same tick is always played in the same way.
struct Play {
    world: SimWorld,
    level: Level,
    player: SimId,
    topics: Vec<String>,
    /// How many ticks the play has. The time of the campaign skips a day after three quarters.
    ticks: u64,
}

impl Play {
    fn new(mods: &Arc<ProfileMods>, rules: &Arc<rules::RuleBook>) -> Result<Self, String> {
        let ground = proving_ground();
        let mut module = (**ground.module().ok_or("the ground has no module")?).clone();
        let [x, y, z] = module.entry.position;
        let strong = |faction, max_hp| Sheet {
            faction,
            max_hp,
            ..Sheet::dev_soldier()
        };
        module.placements.push(Placement::Own(ObjectData {
            sheet: Some(strong(factions::HOSTILE_1, 1_000)),
            ..ObjectData::bare(ObjectKind::Creature, "enemy", [x + ENEMY_M, y, z])
        }));
        module.repute = Repute::at_war([factions::PLAYER, factions::HOSTILE_1]);
        let level = ground
            .with_module(module)
            .with_scripts(no_scripts()?)
            .with_mods(Some(mods.clone()));
        let config = WorldConfig {
            sheet: strong(factions::PLAYER, 1_000),
            ..WorldConfig::one_seat()
        };
        let mut world = SimWorld::new_with_rules(config, level.clone(), Arc::clone(rules))
            .map_err(|why| format!("The mod cannot be played: {why}"))?;
        let first = world.snapshot();
        let player = (first.body(sim::Seat(0)))
            .ok_or("The proving ground has no player")?
            .id;
        let hooks = mods.hooks();
        give_components(&mut world, &hooks, player);
        let topics: Vec<String> = topics_of(&hooks).into_iter().collect();
        let periods = hooks.systems.iter().filter_map(|of| of.cadence.period());
        let longest = periods.max().unwrap_or(0);
        Ok(Self {
            world,
            level,
            player,
            // Each half has a whole period of the slowest system, and all events.
            ticks: LEAST_PLAYED
                .max(2 * longest + 2)
                .max(4 * topics.len() as u64),
            topics,
        })
    }

    /// Plays the tick `tick` and gives the state after it.
    fn step(&mut self, tick: u64) -> sim::Snapshot {
        let count = self.topics.len() as u64;
        // Each event comes at least twice in the second half, so a replay of it hears them all.
        let every = EVENT_EVERY.min(self.ticks / (4 * count.max(1))).max(1);
        if count > 0 && tick.is_multiple_of(every) {
            let topic = self.topics[(tick / every % count) as usize].clone();
            tell(&mut self.world, tick, self.player, topic);
        }
        let mut input = pilot(1, tick, 1);
        if let Some(mut command) = input.get(sim::Seat(0)).copied() {
            command.buttons |= sim::input::buttons::ATTACK;
            input.insert(sim::Seat(0), command);
        }
        if tick == self.ticks * 3 / 4 {
            let seconds = 24 * 3_600;
            input.act(sim::Seat(0), sim::action::Action::SkipTime { seconds });
        }
        sim::step(
            &mut self.world,
            tick,
            &input,
            TICK_MS,
            StepReason::Authority,
        )
    }

    /// Plays the ticks after `from` up to the last one, and gives the state after each of them.
    fn go_on(&mut self, from: u64) -> Vec<Hashes> {
        let last = self.ticks;
        let hashes = |tick| {
            let state = self.step(tick);
            let mut campaign = sim::wire::Writer::default();
            self.world.script_state().encode(&mut campaign);
            let campaign = SnapshotHash(*blake3::hash(&campaign.0).as_bytes());
            [state.hash(), state.authority_hash(), campaign]
        };
        (from + 1..=last).map(hashes).collect()
    }

    /// Compares the states after `from`. `second` was played in this world.
    fn compared(&self, from: u64, first: &[Hashes], second: &[Hashes]) -> Compared {
        let differs_at = first.iter().zip(second).position(|(a, b)| a != b);
        let costs = self.world.mod_costs();
        let fault = |cost: &sim::events::ModCost| {
            let own = [
                &cost.system.last_fault,
                &cost.characters.last_fault,
                &cost.vehicles.last_fault,
                &cost.events.last_fault,
            ];
            own.into_iter().flatten().next().cloned()
        };
        let [hash, authority_hash, campaign_hash] = first[first.len() - 1];
        Compared {
            ticks: second.len() as u64,
            hash,
            authority_hash,
            campaign_hash,
            differs_at: differs_at.map(|nth| from + 1 + nth as u64),
            calls: costs.iter().map(|cost| cost.cost.calls).sum(),
            faults: costs.iter().map(|cost| cost.cost.faults).sum(),
            event_faults: costs.iter().map(|cost| cost.events.faults).sum(),
            last_fault: costs.iter().find_map(fault),
        }
    }
}

/// Plays a moment with `mods` in two new worlds, and compares the states after each tick. A player
/// walks around and fights an enemy. The mods hear each event that they ask for, their systems run,
/// and a day of the campaign passes at once.
pub fn played_twice(
    mods: &Arc<ProfileMods>,
    rules: &Arc<rules::RuleBook>,
) -> Result<Compared, String> {
    let first = Play::new(mods, rules)?.go_on(0);
    let mut play = Play::new(mods, rules)?;
    let second = play.go_on(0);
    Ok(play.compared(0, &first, &second))
}

/// Plays the moment of [`played_twice`], goes back to its middle and plays the second half again,
/// as the game does after it loads a save.
pub fn played_again(
    mods: &Arc<ProfileMods>,
    rules: &Arc<rules::RuleBook>,
) -> Result<Compared, String> {
    let mut play = Play::new(mods, rules)?;
    let middle = play.ticks / 2;
    let kept = (1..=middle).map(|tick| play.step(tick)).last();
    let kept = kept.ok_or("the play has no middle")?;
    // A save has the state of the scripts beside the snapshot, because only the host knows it.
    let scripts = play.world.script_state().clone();
    let first = play.go_on(middle);
    play.world = SimWorld::from_snapshot_with_rules(&kept, play.level.clone(), Arc::clone(rules))
        .map_err(|why| format!("The game cannot go back to an earlier moment: {why}"))?;
    play.world.set_script_state(scripts);
    let second = play.go_on(middle);
    Ok(play.compared(middle, &first, &second))
}

/// Lets the vehicles that `is_own` names fight for a moment, in space and over flat ground. Each
/// one has an enemy of the same kind. The pilots are those that `is_own` names, or a pilot of kjk.
/// It calls the functions for handling, parts, hits, pilots, turrets, missiles and sensors.
pub fn vehicles_tried(
    mods: &Arc<ProfileMods>,
    catalog: &Arc<VehicleCatalog>,
    is_own: impl Fn(&str) -> bool,
) -> Result<Vec<String>, String> {
    let own = catalog.pilots().filter(|pilot| is_own(&pilot.name));
    let mut pilots: Vec<InternId> = own.map(|pilot| pilot.id).collect();
    if pilots.is_empty() {
        pilots.push(InternId::of(PILOT));
    }
    // A vehicle belongs to the trial when the mod changed it, its handling or its parts.
    let vehicles = catalog.vehicles().filter(|def| {
        let tunings = def.record.tuning.of_media();
        let tunings = tunings.into_iter().filter_map(|(.., name)| name);
        std::iter::once(def.name.as_str())
            .chain(tunings)
            .chain(def.record.loadout.values().map(String::as_str))
            .any(&is_own)
    });
    let vehicles = vehicles.map(|def| def.id);
    let loadouts = catalog.loadouts().filter(|of| is_own(&of.name));
    let names: Vec<InternId> = vehicles.chain(loadouts.map(|of| of.id)).collect();

    let mut all = ByMod::new();
    for medium in [Medium::Vacuum, Medium::Air] {
        let flies = |id: &&InternId| {
            let def = catalog.named(**id).map(|(def, _)| def);
            def.is_some_and(|def| !def.is_fixed() && def.tuning(medium) != InternId::NONE)
        };
        let flown = names.iter().filter(flies).take(MOST_VEHICLES);
        let flown: Vec<InternId> = flown.copied().collect();
        if !flown.is_empty() {
            fight(mods, catalog, medium, (&flown, &pilots), &mut all)?;
        }
    }
    Ok(warnings(&all))
}

/// Lets two of each of the `vehicles` fight each other. The `pilots` take turns.
fn fight(
    mods: &Arc<ProfileMods>,
    catalog: &Arc<VehicleCatalog>,
    medium: Medium,
    (vehicles, pilots): (&[InternId], &[InternId]),
    all: &mut ByMod,
) -> Result<(), String> {
    const CELL: CellId = CellId::ROOT;
    let is_space = medium == Medium::Vacuum;
    let solids = match is_space {
        true => BoxWorld::new(),
        false => BoxWorld::floor(10_000.0, 0.0, 1.0),
    };
    let ground = sim::determinism::proving_ground();
    let mut module = (**ground.module().ok_or("the ground has no module")?).clone();
    module.placements.clear();
    let level = Level::new("trial", Arc::new(solids), Arc::new(AnimTable::stand_in()))
        .with_stage_plugins(Vec::new())
        .with_module(module)
        .with_scripts(no_scripts()?)
        .with_vehicles(Arc::clone(catalog))
        .with_mods(Some(mods.clone()));
    let mut frame = CellFrame::root(CELL);
    if is_space {
        frame = frame.of_kind(CellKind::Space);
        (frame.gravity, frame.medium) = (GravityField::ZeroG, Medium::Vacuum);
    }
    let mut universe = Universe::new_multi_cell(1, CELL, frame, WorldConfig::one_seat(), level)
        .map_err(|why| format!("The vehicles of the mods cannot be tried: {why}"))?;
    let mut parts = 0;
    let mut pilots = pilots.iter().cycle();
    for (nth, id) in vehicles.iter().enumerate() {
        let Some((def, fitted)) = catalog.named(*id) else {
            continue;
        };
        for party in [true, false] {
            let side = if party { -1.0 } else { 1.0 };
            let across = (nth as f64 + 0.5) * APART_M;
            let up = match is_space {
                true => 0.0,
                false => f64::from(def.rest_height),
            };
            let at = CraftPos::from_metres([side * APART_M / 2.0, across, up]);
            let at = at.ok_or("The place of the trial is out of reach")?;
            // Both look at each other. Half a turn about the upright axis has the half sine 1.
            let look = match party {
                true => DetQuat::IDENTITY,
                false => DetQuat::about([0.0, 0.0, 1.0], 1.0, 0.0),
            };
            let body = RigidState::at(at, look);
            let mut craft = catalog.craft_with((def, fitted), body, medium, || {
                parts += 1;
                PartInstanceId(parts)
            });
            craft.pilot = pilots.next().map(|pilot| CraftPilot {
                party,
                ..CraftPilot::new(*pilot, factions::HOSTILE_1)
            });
            universe.spawn_craft_in_cell(CELL, &craft);
        }
    }
    let mut input = TickInput::default();
    input.insert(sim::Seat(0), sim::Command::default());
    for tick in 1..=FIGHT_TICKS {
        universe.step(tick, &input, TICK_MS, StepReason::Authority);
    }
    let cell = universe.cell(CELL).ok_or("The area of the trial is gone")?;
    add(all, cell.sim().mod_costs());
    Ok(())
}
