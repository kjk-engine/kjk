//! A trial of a fight between ships (`kjk mod fight`).
//!
//! It runs the fight of an encounter record without a game and without a player. The ship
//! of the players flies by itself, as when its pilot has lost the connection, and its crew
//! fires the turrets. A modder sees from this how hard the fight is.

use std::collections::BTreeMap;
use std::sync::Arc;

use collision::BoxWorld;
use sim_core::SimId;
use sim_world::craft::CraftSystems;
use vehicle_api::{EncounterDef, VehicleCatalog};

use crate::input::TickInput;
use crate::minigame::{Follower, Kind, Rules};
use crate::motion::AnimTable;
use crate::script::{Library, Talents};
use crate::world::{Level, SimWorld, StepReason, WorldConfig};

/// The length of a tick, as in the game.
const TICK_MS: u32 = 8;

/// How a fight went.
#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    /// Whether all enemies are out of action. It is `None` when the time ran out.
    pub won: Option<bool>,
    pub seconds: f32,
    /// The share of the hull that the ship of the players has left.
    pub hull: f32,
    /// When each enemy that is out of action got there, in seconds.
    pub downed_s: Vec<f32>,
    pub enemies: usize,
    /// The points that the ship of the players lost, with those of its shields.
    pub taken: i64,
}

/// The turret fight that the encounter takes the place of. It has as many enemies as the
/// encounter, and no scripts.
fn turret_fight(encounter: &EncounterDef) -> Rules {
    let follower = Follower {
        hp: 1,
        max_hp: 1,
        ..Follower::default()
    };
    Rules {
        player: follower.clone(),
        enemies: vec![follower; encounter.enemies()],
        ..Rules::bare(Kind::Turret)
    }
}

fn level(catalog: &Arc<VehicleCatalog>, encounter: &EncounterDef) -> Result<Level, String> {
    let ground = crate::determinism::proving_ground();
    let mut module = (**ground.module().ok_or("the ground has no module")?).clone();
    module.placements.clear();
    let names = encounter.record.replaces.iter();
    module.name = (names.clone().next()).map_or_else(String::new, |name| name.trim().into());
    let catalog_of_calls = script_ncs::catalog::Catalog::parse("").map_err(|e| e.to_string())?;
    let scripts = Library::new(catalog_of_calls, BTreeMap::new(), Talents::default());
    let anims = Arc::new(AnimTable::stand_in());
    Ok(Level::new("fight", Arc::new(BoxWorld::new()), anims)
        .with_stage_plugins(Vec::new())
        .with_module(module)
        .with_scripts(scripts)
        .with_vehicles(Arc::clone(catalog))
        .with_minigame(turret_fight(encounter)))
}

/// Runs the fight for `most_s` seconds at most. Another `seed` gives another course of the
/// fight.
pub fn run(
    catalog: &Arc<VehicleCatalog>,
    encounter: &EncounterDef,
    seed: u64,
    most_s: u32,
) -> Result<Outcome, String> {
    let level = level(catalog, encounter)?;
    if level.ship_fight().is_none() {
        return Err(format!("`{}` replaces no fight", encounter.name));
    }
    let config = WorldConfig {
        seed,
        ..WorldConfig::one_seat()
    };
    let start = Level::arena().with_stage_plugins(Vec::new());
    let mut world = SimWorld::new(config, start).map_err(|error| error.to_string())?;
    (world.install(level, None)).map_err(|error| error.to_string())?;
    let mut outcome = Outcome {
        won: None,
        seconds: 0.0,
        hull: 1.0,
        downed_s: Vec::new(),
        enemies: encounter.enemies(),
        taken: 0,
    };
    let points = |systems: &CraftSystems| {
        let shields: i64 = systems.shields.iter().map(|side| i64::from(*side)).sum();
        i64::from(systems.hull) + shields
    };
    let mut had: Option<i64> = None;
    for tick in 1..=u64::from(most_s) * 1_000 / u64::from(TICK_MS) {
        // No player is there, so the ship's own pilot flies.
        let nobody = TickInput::default();
        crate::step(&mut world, tick, &nobody, TICK_MS, StepReason::Authority);
        outcome.seconds = (tick * u64::from(TICK_MS)) as f32 / 1_000.0;
        let fight = (world.script_state().ship_fight.as_ref()).ok_or("the fight is gone")?;
        let (ship, is_lost) = (fight.ship, fight.is_lost());
        let down = (fight.hit_points.iter().skip(1))
            .filter(|points| points.unwrap_or(0) <= 0)
            .count();
        outcome.downed_s.resize(down, outcome.seconds);
        if let Some((systems, whole)) = ship.and_then(|ship| own(&mut world, catalog, ship)) {
            let has = points(&systems);
            outcome.taken += had.map_or(0, |had| (had - has).max(0));
            had = Some(has);
            outcome.hull = systems.hull.max(0) as f32 / whole.max(1) as f32;
        }
        if is_lost || down >= outcome.enemies {
            outcome.won = Some(!is_lost);
            break;
        }
    }
    Ok(outcome)
}

/// The systems of the players' ship, and how many points its hull has when it is whole.
fn own(world: &mut SimWorld, catalog: &VehicleCatalog, ship: SimId) -> Option<(CraftSystems, i32)> {
    let craft = world.craft(ship)?;
    let vehicle = catalog.vehicle(craft.body?.class)?;
    Some((craft.systems?, vehicle.record.hull_points))
}
