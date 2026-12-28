//! The hooks of a crate in native code.
//!
//! A mod reaches the simulation through the functions of a WASM module (`docs/WASM.md`). A crate
//! that is part of the program can do all of the same without WASM: it gives a [`NativeHooks`]
//! from [`SimPlugin::hooks`](crate::SimPlugin::hooks). The simulation runs these hooks in the
//! same places, with the same limits and with the same undo as those of a mod.
//!
//! Some things have a registry of their own, because only one crate can provide them or because
//! records name them. These are the handling models, the AI pilots, the turrets, the missiles and
//! the damage step of vehicles (`vehicle_api`), and the providers of space (`space_api`).

use std::sync::Arc;

use sim_core::SimId;
use sim_core::cold_cx::{ConditionHook, KvNamespaceSpec, SaveUpgradeHook};
use sim_core::craft::{CraftDamageHook, PartHook, PlanHook};
use sim_core::events::EventHook;
use sim_core::faction::Regard;
use sim_core::hooks::{
    AiTactic, CombatTickHook, ComponentLifetime, ComponentPlaces, ComponentSize, ComponentSync,
    ComponentTick, DamageHook, EntityKinds, ModAction, ModeChangeHook, MotionHook, PowerEffect,
    SaberMove, StatusEffect,
};
use sim_core::interact::ActorHook;
use sim_core::prices::PriceHook;
use sim_core::services::{NativeService, Services};
use sim_core::systems::{Cadence, SystemHook};
use sim_core::tables::TableSpec;

/// The number of the first crate with hooks. The next ones follow. The mods of a profile count
/// from 0, and the combat modes of the program have the numbers from
/// `combat_api::BUILTIN_INDEX_BASE` on.
pub const FIRST_NATIVE: u16 = 0xFE00;

/// A component of a crate. Its number is its place in [`NativeHooks::components`].
#[derive(Debug, Clone)]
pub struct NativeComponent {
    pub id: String,
    pub size: ComponentSize,
    pub sync: ComponentSync,
    pub lifetime: ComponentLifetime,
    pub places: ComponentPlaces,
    /// The entities that can have it.
    pub on: EntityKinds,
}

/// The work of a crate at a fixed rate, as `kjk_system_tick` and `kjk_on_time_advance` do it.
pub struct NativeSystem {
    pub cadence: Cadence,
    /// Whether it also runs while conversations have stopped the world.
    pub run_in_dialogue: bool,
    /// Whether it hears of time skips.
    pub on_time_advance: bool,
    pub hook: Arc<dyn SystemHook>,
}

/// Two characters of players in different groups.
#[derive(Debug, Clone, Copy)]
pub struct Strangers<'a> {
    /// The two characters. The one with the smaller number comes first.
    pub who: [SimId; 2],
    /// Their groups.
    pub groups: [u32; 2],
    /// The name of the area, in lower case letters. It is empty in space.
    pub area: &'a str,
}

/// Decides how players in different groups stand to each other when no other rule says it. It
/// takes the place of the key `players` under `[session]`.
///
/// The host asks it when somebody comes into an area or something about the factions changes, and
/// it sends the answers to the players. The rule can only use what [`Strangers`] has. The same
/// question must always get the same answer.
pub trait PlayersRule: Send + Sync {
    fn of(&self, strangers: &Strangers<'_>) -> Regard;
}

/// The hooks of one crate for one world. Two worlds never share a hook, so
/// [`SimPlugin::hooks`](crate::SimPlugin::hooks) makes new ones in each call.
#[derive(Default)]
pub struct NativeHooks {
    /// The id under which the crate keeps its values, tables and components in a save. It is the
    /// id of the crate's [`NativePlugin`](crate::NativePlugin).
    pub id: String,
    /// Where the crate stands among the mods. Those with the lower number come first, and a mod
    /// has 0 when it does not say.
    pub priority: i32,
    /// `kjk_on_damage`
    pub damage: Vec<Box<dyn DamageHook>>,
    /// `kjk_tick`
    pub status: Vec<Box<dyn StatusEffect>>,
    /// `kjk_apply`
    pub power: Vec<Box<dyn PowerEffect>>,
    /// `kjk_score`
    pub tactic: Vec<Box<dyn AiTactic>>,
    /// `kjk_eval_move`
    pub saber_move: Vec<Box<dyn SaberMove>>,
    /// `kjk_on_action`
    pub action: Vec<Box<dyn ModAction>>,
    /// `kjk_component_tick`
    pub component_tick: Vec<Box<dyn ComponentTick>>,
    /// `kjk_move_tick`
    pub motion: Vec<Box<dyn MotionHook>>,
    /// `kjk_combat_tick`
    pub combat_tick: Vec<Box<dyn CombatTickHook>>,
    /// `kjk_on_mode_change`
    pub mode_change: Vec<Box<dyn ModeChangeHook>>,
    /// `kjk_on_event`, each with a topic. A topic can end in `*`.
    pub events: Vec<(String, Box<dyn EventHook>)>,
    /// The conditions of conversations that the crate answers, by the name of the script.
    pub conditions: Vec<(String, Arc<dyn ConditionHook>)>,
    /// `kjk_system_tick`
    pub system: Option<NativeSystem>,
    /// `kjk_price_quote`
    pub prices: Vec<Arc<dyn PriceHook>>,
    /// `kjk_on_craft_damage`
    pub craft_damage: Vec<Arc<dyn CraftDamageHook>>,
    /// `kjk_part_tick`
    pub craft_parts: Vec<Arc<dyn PartHook>>,
    /// `kjk_pilot_plan`
    pub craft_planners: Vec<Arc<dyn PlanHook>>,
    /// `kjk_actor_tick`
    pub actors: Vec<Arc<dyn ActorHook>>,
    pub components: Vec<NativeComponent>,
    /// The values that the crate keeps in the save. Without it the crate can keep none.
    pub values: Option<KvNamespaceSpec>,
    /// The campaign tables of the crate.
    pub tables: Vec<TableSpec>,
    /// `kjk_service_call`. Each is an interface, such as `my_crate.prices@1`, with its service. A
    /// mod that offers the same interface goes before the crate.
    pub services: Vec<(String, Arc<dyn NativeService>)>,
    /// How the hooks of the crate ask the services of mods and of other crates.
    pub asks: Option<Services>,
    /// The version of what the crate keeps in the save. It goes up when the meaning changes. A
    /// save keeps the version, and a save with a higher one is refused. With 0 the save has no
    /// version of the crate.
    pub schema_version: u32,
    /// `kjk_on_save_upgrade`. It runs when a save with a lower version is loaded.
    pub save_upgrade: Option<Box<dyn SaveUpgradeHook>>,
    /// How players in different groups stand to each other. When several crates have such a rule,
    /// that of the first one counts.
    pub players: Option<Arc<dyn PlayersRule>>,
}
