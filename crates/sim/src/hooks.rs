//! The hook lists of a world, and the code that runs them at their sites
//! (`docs/SIM.md`, section "Hooks"). The hooks' traits and flat values are
//! `sim_core::hooks`, re-exported here.
//!
//! There are five sites:
//! - `combat::damage::assess_with_rules` runs the damage hooks on each hit
//!   after its damage is final.
//! - `world::harm::hurt` runs the status hooks on each running lasting effect
//!   of each character, once a step, before the effects are settled.
//! - `world::scripts::scripts` runs the power hooks on each cast after the
//!   cast's impact script has run.
//! - `world::minds::think` runs the enemy tactic hooks each time a character
//!   chooses a power, an item or a grenade, on the authority only.
//! - `MoveSite::eval` runs the lightsaber move hooks, together with the
//!   level's mod styles, where a character starts a lightsaber move
//!   (`motion::saber`), where its blow is dealt (`world::sabers`), and where
//!   a block spends block points (`world::sabers::duel`).
//!
//! A site with an empty list asks `HookList::is_empty` and does nothing
//! else, so a world with no hooks steps exactly as it did before hooks
//! existed.

pub use combat_api::{
    BUILTIN_INDEX_BASE, BUILTIN_INDEX_MAX, CombatModeRegistry, CombatModeRegistryBuilder,
    ComponentRow, ModeAnimDriver, ModeCaps, ModeComponentSpec, ModeDescription, ModeHudSlot,
    ModeSettingKind, ModeSettingSpec, RegisteredMode, is_builtin_index,
};
pub use sim_core::hooks::*;

use std::cmp::Reverse;

use bevy_ecs::prelude::Resource;
use script_ncs::vm::ObjectId;
use sim_core::EffectIds;

use crate::combat::Fighter;
use crate::combat::choose;
use crate::combat::damage::Blow;
use crate::combat::effects::{self, Effects, LASTING_SLOTS, Lasting, Modifies};
use crate::combat::items;
use crate::combat::sheet::Delivery;
use crate::script::Cast;
use crate::script::effects::{Applied, Effect};
use crate::snapshot::SimId;

pub use sim_world::modes::SimModeSpec;
pub use sim_world::notice::ModNoticeSink;

/// The hooks of a world, one ordered list for each kind.
///
/// A world built in a level that has a profile's mods (`Level::with_mods`)
/// starts with the hooks those mods make (`ModHooks::hooks`). A world built
/// in any other level starts with none. `SimWorld::set_hooks` replaces them
/// outside any step. No system changes them during a tick. They are not part
/// of a snapshot or a save.
#[derive(Resource, Default)]
pub struct Hooks {
    pub damage: HookList<dyn DamageHook>,
    pub status: HookList<dyn StatusEffect>,
    pub power: HookList<dyn PowerEffect>,
    pub tactic: HookList<dyn AiTactic>,
    pub saber_move: sim_world::SharedSaberMoves,
    pub action: HookList<dyn ModAction>,
    pub component_tick: HookList<dyn ComponentTick>,
    pub motion: HookList<dyn MotionHook>,
    pub combat_tick: HookList<dyn CombatTickHook>,
    pub mode_change: HookList<dyn ModeChangeHook>,
    /// Stable `sim_mod_index -> mod_id` mapping for deterministic per-mod RNG
    /// namespaces and runtime setting lookups (PR 5.2).
    pub mod_ids: std::collections::BTreeMap<u32, String>,
    /// The mods that may remove vehicles and objects in space that they did not create
    /// (`remove_vehicles` under `[capabilities]`), by their `mod_index`.
    pub vehicle_removers: std::collections::BTreeSet<u32>,
    /// Declared `[settings.<key>]` defaults across mounted mods (PR 5.2).
    pub mod_settings: Vec<ModSettingDefault>,
    /// Component descriptors registered by the profile's mods (Phase 2B.3).
    pub components: Vec<ComponentDescriptor>,
    /// Lifetime (`entity` / `area` / `game`) of registered mod components keyed by
    /// `(mod_index, local_index)` (Phase F). Absent entries default to `Entity`.
    pub component_lifetimes: std::collections::BTreeMap<(u32, u16), ComponentLifetime>,
    /// Where the rows of these components store places, by `(mod_index,
    /// local_index)`. A component without an entry does not say.
    pub component_places: std::collections::BTreeMap<(u32, u16), ComponentPlaces>,
    /// The entities that a component can belong to, by the same keys. A component without an
    /// entry can belong to every entity.
    pub component_kinds: std::collections::BTreeMap<(u32, u16), EntityKinds>,
    /// Authority-to-`all_peers` staggered mirror rules run in `Stage::ModMirror` (PR 4.2).
    pub mirrors: Vec<ComponentMirrorRule>,
    /// Bit slices of `Command::extra` allocated to each mod's `held` inputs.
    pub input_ranges: Vec<ModInputRange>,
    /// `(mod_index, tag)` pairs for mod actions that run while the party
    /// is paused, in a step in which no time passes
    /// (`pause_policy = "run_zero_dt"` or `during_pause = true`).
    pub pause_actions: std::collections::BTreeSet<(u16, u16)>,
    /// The channels of the actions that a player can only give in a seat of a vehicle
    /// (`channel` under `[inputs.<id>]`), by `(mod_index, tag)`.
    pub action_channels: std::collections::BTreeMap<(u16, u16), String>,
    /// The `[sim]` sections of the profile's mods, in `mod_index` order
    /// (PR 5.1).
    pub sim_modes: Vec<SimModeSpec>,
    /// Resolved `feat.2da` row indices for each mod's `[wasm].rows` entries
    /// (table == `"feat"`), keyed by `mod_index`, preserving positional bit
    /// slots (`None` when a feat label was unresolved) for `MotionCtx::feat_mask`.
    pub mod_feat_rows: std::collections::BTreeMap<u32, Vec<Option<u16>>>,
    /// Optional host-side feat gate for `kjk_move_tick` (`[wasm].motion_require_feat`).
    /// When present for `mod_index`, actors lacking that feat row skip WASM entirely.
    pub motion_require_feat: std::collections::BTreeMap<u32, Option<u16>>,
    /// Optional host-side `AllPeers` component gate for `kjk_move_tick`
    /// (`[wasm].motion_require_component`), storing the component's `local_index`.
    pub motion_require_component: std::collections::BTreeMap<u32, u16>,
    /// World-scoped KV namespace quotas and exported prefixes declared by mounted mods (PR 4.3).
    pub kv_specs: Vec<sim_core::cold_cx::KvNamespaceSpec>,
    /// Sim-affecting mod manifest records embedded into saves (PR 4.3).
    pub mod_records: Vec<sim_core::cold_cx::SavedModRecord>,
    /// Authority-only save-upgrade hooks keyed by `sim_mod_index` (PR 4.3).
    pub save_upgrades:
        std::collections::BTreeMap<u32, (String, Box<dyn sim_core::cold_cx::SaveUpgradeHook>)>,
    /// Authority-only `ModEventBus` subscribers dispatched in `Stage::ModEvents` (PR 4.5).
    pub event_hooks: Vec<sim_core::events::EventSubscription>,
    /// The conditions of conversations that a mod answers in the place of the game's script,
    /// by the script's name in lower case letters.
    pub conditions: std::collections::BTreeMap<String, sim_core::cold_cx::Condition>,
    /// The campaign tables that the mods declare (`[tables.<name>]`).
    pub table_specs: Vec<sim_core::tables::TableSpec>,
    /// The systems of mods that run at a fixed rate (`[wasm.system]`), in the order of the
    /// mods.
    pub systems: Vec<sim_core::systems::System>,
    /// The groups of creatures that the mods declare (`[encounters.<name>]`).
    pub encounters: Vec<ModEncounter>,
    /// The services of the mods and the crates, and those who ask them.
    pub services: sim_core::services::RpcHub,
    /// The hooks that change the prices of stores, in the load order of the mods.
    pub prices: Vec<sim_core::prices::PriceSource>,
    /// The hooks that change what hits do to crafts, in the load order of the mods.
    pub craft_damage: Vec<sim_core::craft::ModHook<dyn sim_core::craft::CraftDamageHook>>,
    /// The functions that work for the parts of vehicles, in the load order of the mods.
    pub craft_parts: Vec<sim_core::craft::ModHook<dyn sim_core::craft::PartHook>>,
    /// The functions that plan for AI pilots, in the load order of the mods.
    pub craft_planners: Vec<sim_core::craft::ModHook<dyn sim_core::craft::PlanHook>>,
    /// The functions that run in every tick for the characters with a component of the mod, in
    /// the load order of the mods.
    pub actors: Vec<sim_core::craft::ModHook<dyn sim_core::interact::ActorHook>>,
    /// What the project decides about its sessions (`[session]`).
    pub session: sim_core::campaign::SessionRules,
    /// How players in different groups stand to each other, when a crate of the project decides it.
    /// It goes before the key `players` in the rules of the session.
    pub players: Option<std::sync::Arc<dyn sim_world::native_hooks::PlayersRule>>,
    /// What counts the costs of each mod's code, by `sim_mod_index`. The simulation never
    /// reads it.
    pub costs: std::collections::BTreeMap<u32, std::sync::Arc<sim_core::costs::Meter>>,
}

/// A group of creatures that a mod can bring into an area (`Request::Encounter`).
#[derive(Debug, Clone, PartialEq)]
pub struct ModEncounter {
    pub mod_id: String,
    pub name: String,
    /// The templates of the creatures, each with a number of creatures.
    pub creatures: Vec<(String, u8)>,
    /// How far from the character they can appear, in metres.
    pub range_m: f32,
}

/// What a mod answers to the condition `script` of a conversation. `people` are its owner and the
/// character who talks with it. `None` when no mod answers it. A call that fails counts as "no",
/// like a script that the game does not have.
pub(crate) fn condition(
    hooks: &Hooks,
    script: &str,
    people: [SimId; 2],
    (kv, factions): (&crate::kv::ModKvStore, &dyn sim_core::faction::Factions),
    moment: sim_core::cold_cx::Moment,
) -> Option<bool> {
    if hooks.conditions.is_empty() {
        return None;
    }
    let name = script.to_ascii_lowercase();
    let of = hooks.conditions.get(&name)?;
    let mut reader = crate::kv::KvReader { kv, factions };
    let mut cx =
        sim_core::cold_cx::ColdCx::new(of.mod_id.as_str(), of.mod_index, 0, true, &mut reader)
            .at(moment);
    Some(of.hook.holds(&name, people, &mut cx).unwrap_or(false))
}

/// The record of a crate in native code that a save keeps. The program itself is its version.
pub(crate) fn native_record(id: &str, schema_version: u32) -> sim_core::cold_cx::SavedModRecord {
    sim_core::cold_cx::SavedModRecord {
        id: id.to_owned(),
        version: String::new(),
        schema_version,
        digest: [0; 32],
    }
}

impl Hooks {
    /// Sorted, deduplicated mod IDs that both register a `kjk_move_tick`
    /// motion hook and declare at least one `AllPeers` component. Prediction
    /// rollback hashing tracks only these tables so authority-only damage/buff
    /// components never trigger false rollbacks.
    pub fn predicted_motion_mod_ids(&self) -> Vec<String> {
        if self.motion.is_empty() || self.components.is_empty() {
            return Vec::new();
        }
        let motion_mods: std::collections::BTreeSet<u32> =
            self.motion.keys().map(|k| k.mod_index).collect();
        let mut ids: Vec<String> = self
            .components
            .iter()
            .filter(|d| d.sync == ComponentSync::AllPeers && motion_mods.contains(&d.mod_index))
            .map(|d| d.mod_id.clone())
            .collect();
        ids.sort();
        ids.dedup();
        ids
    }

    /// Adds the hooks of a crate in native code. `nth` is its place among the crates with hooks.
    pub fn add_native(&mut self, nth: u16, native: sim_world::NativeHooks) {
        use sim_core::craft::ModHook;

        let mod_index = u32::from(sim_world::native_hooks::FIRST_NATIVE + nth);
        let sim_world::NativeHooks {
            id: mod_id,
            priority,
            damage,
            status,
            power,
            tactic,
            saber_move,
            action,
            component_tick,
            motion,
            combat_tick,
            mode_change,
            events,
            conditions,
            system,
            prices,
            craft_damage,
            craft_parts,
            craft_planners,
            actors,
            components,
            values,
            tables,
            services,
            asks,
            schema_version,
            save_upgrade,
            players,
        } = native;
        self.players = self.players.take().or(players);
        for (interface, service) in services {
            (self.services).offer(&interface, (mod_index, &mod_id), service);
        }
        if let Some(asks) = asks {
            asks.connect(self.services.clone(), mod_index);
        }
        if schema_version > 0 {
            self.mod_records
                .push(native_record(&mod_id, schema_version));
        }
        if let Some(hook) = save_upgrade {
            (self.save_upgrades).insert(mod_index, (mod_id.clone(), hook));
        }
        let key = |entry: u32| HookKey {
            priority,
            mod_index,
            entry,
        };
        // The number `mod_index` belongs to this crate alone, so no key is there already.
        macro_rules! add {
            ($($list:ident),*) => {$(
                for (entry, hook) in (0..).zip($list) {
                    let added = self.$list.insert(key(entry), hook);
                    debug_assert!(added.is_ok(), "a hook of {mod_id} has the key of another one");
                }
            )*};
        }
        add!(
            damage,
            status,
            power,
            tactic,
            saber_move,
            action,
            component_tick,
            motion,
            combat_tick,
            mode_change
        );
        fn with_mod<T: ?Sized>(
            (mod_index, mod_id): (u32, &str),
            hooks: Vec<std::sync::Arc<T>>,
        ) -> impl Iterator<Item = ModHook<T>> {
            hooks.into_iter().map(move |hook| ModHook {
                mod_index,
                mod_id: mod_id.to_owned(),
                hook,
            })
        }
        let of = (mod_index, mod_id.as_str());
        self.craft_damage.extend(with_mod(of, craft_damage));
        self.craft_parts.extend(with_mod(of, craft_parts));
        self.craft_planners.extend(with_mod(of, craft_planners));
        self.actors.extend(with_mod(of, actors));
        self.prices.extend(
            prices
                .into_iter()
                .map(|hook| sim_core::prices::PriceSource {
                    mod_index,
                    mod_id: mod_id.clone(),
                    hook,
                }),
        );
        let events = (0..).zip(events).map(|(entry, (topic_filter, hook))| {
            sim_core::events::EventSubscription {
                key: key(entry),
                mod_id: mod_id.clone(),
                topic_filter,
                hook,
            }
        });
        self.event_hooks.extend(events);
        self.event_hooks.sort_by_key(|of| of.key);
        for (script, hook) in conditions {
            // The mod of a player goes before the crate.
            let condition = self.conditions.entry(script.to_ascii_lowercase());
            condition.or_insert_with(|| sim_core::cold_cx::Condition {
                mod_index,
                mod_id: mod_id.clone(),
                hook,
            });
        }
        self.systems
            .extend(system.map(|system| sim_core::systems::System {
                mod_index,
                mod_id: mod_id.clone(),
                cadence: system.cadence,
                run_in_dialogue: system.run_in_dialogue,
                on_time_advance: system.on_time_advance,
                hook: system.hook,
            }));
        for (local_index, component) in (0..).zip(components) {
            let at = (mod_index, local_index);
            self.component_lifetimes.insert(at, component.lifetime);
            self.component_places.insert(at, component.places);
            self.component_kinds.insert(at, component.on);
            self.components.push(ComponentDescriptor {
                mod_id: mod_id.clone(),
                component_id: component.id,
                size: component.size,
                sync: component.sync,
                mod_index,
                local_index,
            });
        }
        self.kv_specs.extend(values);
        self.table_specs.extend(tables);
        self.mod_ids.insert(mod_index, mod_id);
    }

    /// Whether no list has a hook.
    pub fn is_empty(&self) -> bool {
        self.damage.is_empty()
            && self.status.is_empty()
            && self.power.is_empty()
            && self.tactic.is_empty()
            && self.saber_move.is_empty()
            && self.action.is_empty()
            && self.component_tick.is_empty()
            && self.motion.is_empty()
    }

    /// The `held` input bits from `extra` belonging to `mod_index`, shifted
    /// down to bit 0. Returns 0 when the mod declared no `held` inputs.
    #[inline]
    pub fn mod_inputs(&self, mod_index: u32, extra: u64) -> u64 {
        mod_inputs_for(&self.input_ranges, mod_index, extra)
    }

    /// Whether `Action::Mod { mod_index, tag, .. }` may run during a pause.
    #[inline]
    pub fn action_passes_break(&self, mod_index: u16, tag: u16) -> bool {
        self.pause_actions.contains(&(mod_index, tag))
    }

    /// Replaces the built-in combat mode metadata (mode specs, component
    /// tables, pause-safe action tags, and settings defaults) in `self` with
    /// the entries of `registry`. Profile mod entries remain unchanged.
    pub fn merge_combat_modes(&mut self, registry: &CombatModeRegistry) {
        let is_builtin_u32 = |idx: u32| u16::try_from(idx).is_ok_and(combat_api::is_builtin_index);
        self.mod_ids.retain(|&idx, _| !is_builtin_u32(idx));
        self.sim_modes
            .retain(|spec| !combat_api::is_builtin_index(spec.mod_index));
        self.components.retain(|c| !is_builtin_u32(c.mod_index));
        self.component_lifetimes
            .retain(|&(idx, _), _| !is_builtin_u32(idx));
        self.component_places
            .retain(|&(idx, _), _| !is_builtin_u32(idx));
        self.pause_actions
            .retain(|&(idx, _)| !combat_api::is_builtin_index(idx));
        self.mod_settings.retain(|s| !is_builtin_u32(s.mod_index));
        if registry.is_empty() {
            return;
        }
        let mut modes_changed = false;
        for entry in registry.entries() {
            let mod_index_u32 = entry.mod_index();
            let Some(mod_index_u16) = entry.mod_index_u16() else {
                continue;
            };
            let desc = entry.description();
            // If a legacy manifest-only profile stub with the same mode id
            // exists at a different index without its own hooks, supersede it
            // so the built-in native mode owns that id cleanly.
            let stale_indices: Vec<u32> = self
                .mod_ids
                .iter()
                .filter(|(idx, id)| {
                    let idx = **idx;
                    idx != mod_index_u32
                        && id.eq_ignore_ascii_case(&desc.id)
                        && registry.by_mod_index(idx).is_none()
                        && !self.action.keys().any(|k| k.mod_index == idx)
                })
                .map(|(&idx, _)| idx)
                .collect();
            for stale in stale_indices {
                self.mod_ids.remove(&stale);
                self.sim_modes
                    .retain(|spec| u32::from(spec.mod_index) != stale);
                self.components.retain(|c| c.mod_index != stale);
                self.component_lifetimes.retain(|&(idx, _), _| idx != stale);
                self.component_places.retain(|&(idx, _), _| idx != stale);
                self.component_kinds.retain(|&(idx, _), _| idx != stale);
                self.pause_actions
                    .retain(|&(idx, _)| u32::from(idx) != stale);
                self.action_channels
                    .retain(|&(idx, _), _| u32::from(idx) != stale);
                self.mod_settings.retain(|s| s.mod_index != stale);
                modes_changed = true;
            }
            self.mod_ids
                .entry(mod_index_u32)
                .or_insert_with(|| desc.id.clone());
            if !self
                .sim_modes
                .iter()
                .any(|spec| spec.mod_index == mod_index_u16)
            {
                self.sim_modes.push(SimModeSpec {
                    mod_index: mod_index_u16,
                    caps: desc.caps,
                    ground_nav: desc.ground_nav,
                    switchable: desc.switchable,
                });
                modes_changed = true;
            }
            for comp in &desc.components {
                if !self.components.iter().any(|existing| {
                    existing.mod_index == mod_index_u32 && existing.local_index == comp.local_index
                }) {
                    self.components.push(ComponentDescriptor {
                        mod_id: desc.id.clone(),
                        component_id: comp.component_id.clone(),
                        size: comp.size,
                        sync: comp.sync,
                        mod_index: mod_index_u32,
                        local_index: comp.local_index,
                    });
                }
                if comp.lifetime != ComponentLifetime::Entity {
                    self.component_lifetimes
                        .entry((mod_index_u32, comp.local_index))
                        .or_insert(comp.lifetime);
                }
                self.component_places
                    .entry((mod_index_u32, comp.local_index))
                    .or_insert_with(|| comp.places.clone());
            }
            for &tag in &desc.pause_action_tags {
                self.pause_actions.insert((mod_index_u16, tag));
            }
            for setting in &desc.settings {
                if !self.mod_settings.iter().any(|existing| {
                    existing.mod_index == mod_index_u32 && existing.key == setting.key
                }) {
                    self.mod_settings.push(ModSettingDefault {
                        mod_index: mod_index_u32,
                        mod_id: desc.id.clone(),
                        key: setting.key.clone(),
                        default: setting.default.clone(),
                        choices: setting.choices().to_vec(),
                        sim_relevant: setting.sim_relevant,
                    });
                }
            }
        }
        if modes_changed {
            self.sim_modes.sort_by_key(|spec| spec.mod_index);
        }
    }

    /// Locks a single Odyssey-native combat mode as non-switchable for a
    /// JA-free session without mutating the compiled `CombatModeRegistry` (so
    /// peer capability negotiation stays identical across JA and non-JA
    /// machines). Returns the locked `mod_index`, if any.
    pub fn lock_odyssey_modes(&mut self) -> Option<u16> {
        lock_odyssey_mode_specs(&mut self.sim_modes)
    }
}

/// Locks a single Odyssey-native combat mode (`ground_nav` or `KOTOR_RIG`) as
/// non-switchable for a JA-free session, preferring built-in Classic
/// (`mod_index == 0`) and removing any competing combat/ground-nav modes so
/// two combat modes cannot run simultaneously. Returns the locked `mod_index`.
pub fn lock_odyssey_mode_specs(specs: &mut Vec<SimModeSpec>) -> Option<u16> {
    let is_odyssey =
        |spec: &SimModeSpec| spec.ground_nav || spec.caps.contains(ModeCaps::KOTOR_RIG);
    let chosen_index = specs
        .iter()
        .find(|spec| spec.mod_index == 0 && is_odyssey(spec))
        .or_else(|| specs.iter().find(|spec| is_odyssey(spec)))
        .map(|spec| spec.mod_index)?;
    let chosen_caps = specs
        .iter()
        .find(|spec| spec.mod_index == chosen_index)
        .map(|spec| spec.caps)
        .unwrap_or(ModeCaps::NONE);
    specs.retain(|spec| {
        spec.mod_index == chosen_index
            || (!is_odyssey(spec)
                && !spec.caps.contains(ModeCaps::COMBAT_ACTION)
                && spec.caps.common(chosen_caps).is_empty())
    });
    if let Some(spec) = specs.iter_mut().find(|spec| spec.mod_index == chosen_index) {
        spec.switchable = false;
    }
    Some(chosen_index)
}

pub use sim_world::hooks::{ComponentRowReader, MoveSite, mod_inputs_for};

/// The mods of a profile, as a level carries them (`Level::with_mods`). The
/// game makes one when it opens an install with a mod profile
/// (`session::mod_hooks::hooks_of`), and every world built in a level that
/// carries it starts with the hooks it makes. A world built from a snapshot,
/// a save, a recording or a level change therefore has the profile's hooks
/// with no other step.
pub trait ModHooks: Send + Sync {
    /// The hooks of the profile's mods for one world. Each hook's key has
    /// its mod's position in the profile's load order as `mod_index`. Each
    /// call makes hooks of their own, so two worlds never share a hook's
    /// state, its lock or its faults.
    fn hooks(&self) -> Hooks;

    /// The digest of the profile, which co-op peers compare and a recording
    /// keeps (`Recording::profile`).
    fn digest(&self) -> [u8; 32];

    /// What the project of the profile decides about its sessions, without starting any mod.
    fn session(&self) -> sim_core::campaign::SessionRules {
        self.hooks().session
    }

    /// `(mod_index, tag)` pairs of mod actions that run while the party is
    /// paused, in a step in which no time passes.
    fn pause_actions(&self) -> &[(u16, u16)] {
        &[]
    }

    /// The `[sim]` sections of the profile's mods (PR 5.1).
    fn sim_modes(&self) -> &[SimModeSpec] {
        &[]
    }

    /// Component descriptors declared by the profile's mods (Phase 2B.3).
    fn components(&self) -> &[ComponentDescriptor] {
        &[]
    }

    /// Component mirror rules declared by the profile's mods (PR 4.2).
    fn mirrors(&self) -> &[ComponentMirrorRule] {
        &[]
    }

    /// World-scoped KV namespace specs declared by the profile's mods (PR 4.3).
    fn kv_specs(&self) -> &[sim_core::cold_cx::KvNamespaceSpec] {
        &[]
    }

    /// Sim-affecting mod manifest records embedded in saves (PR 4.3).
    fn mod_records(&self) -> &[sim_core::cold_cx::SavedModRecord] {
        &[]
    }

    /// Declared `[settings.<key>]` defaults across mounted mods (PR 5.2).
    fn mod_settings(&self) -> &[ModSettingDefault] {
        &[]
    }

    /// The mods of the profile whose code works only while one area is active. A world with
    /// several areas refuses a profile that has any.
    fn one_area(&self) -> &[String] {
        &[]
    }

    /// Combat modes provided by this profile.
    fn combat_modes(&self) -> CombatModeRegistry {
        CombatModeRegistry::new()
    }
}

/// The empty damage list, for a hit that runs no hooks.
static NO_DAMAGE_HOOKS: HookList<dyn DamageHook> = HookList::new();

/// The damage hooks a hit runs, and what they see of its target: its ID,
/// its lasting effects (none for a door or a placeable), the moment of
/// the hit (sim ms), the spell row that dealt it (0 if not a spell), and
/// optional mod component read/write hooks.
pub struct DamageSite<'a> {
    pub hooks: &'a HookList<dyn DamageHook>,
    pub target: SimId,
    pub effects: Option<&'a Effects>,
    pub now: u64,
    pub spell: u16,
    pub components: Option<&'a crate::components::ModComponentTables>,
    pub writes: Option<&'a mut Vec<(u32, CompWrite)>>,
}

impl DamageSite<'static> {
    /// A hit that runs no hooks.
    pub fn none() -> DamageSite<'static> {
        DamageSite {
            hooks: &NO_DAMAGE_HOOKS,
            target: SimId(NO_ID),
            effects: None,
            now: 0,
            spell: 0,
            components: None,
            writes: None,
        }
    }
}

impl DamageSite<'_> {
    /// Whether the hooks run on `blow`. They run when the list has a hook,
    /// on every blow except the story's death (`EffectDeath`), so that no
    /// mod can stop a death the story needs.
    #[inline]
    pub(crate) fn runs_on(&self, blow: &Blow) -> bool {
        !self.hooks.is_empty() && !blow.source.is_death()
    }

    /// Runs the damage hooks on `blow`, whose final damage is `damage`
    /// (hundredths) of the type row `damage_type`. Returns the damage the
    /// hooks leave and the status they ask for. The caller asks `runs_on`
    /// first.
    pub(crate) fn run(
        &mut self,
        blow: &Blow,
        damage: i32,
        damage_type: Option<u8>,
    ) -> (i32, Option<StatusRequest>) {
        let mut views = [LastingView::default(); LASTING_SLOTS];
        let count = self
            .effects
            .map_or(0, |effects| running_views(effects, self.now, &mut views));
        let mut entities = Vec::with_capacity(2);
        if let Some(attacker) = blow.attacker {
            entities.push(attacker);
        }
        if !entities.contains(&self.target) {
            entities.push(self.target);
        }
        let mut comp_rows = Vec::new();
        let mut mod_writes = Vec::new();
        let mut acc = DamageMod::default();
        for (key, hook) in self.hooks.keyed() {
            if let Some(tables) = self.components {
                tables.collect_rows_for_mod(key.mod_index, &entities, false, &mut comp_rows);
            } else {
                comp_rows.clear();
            }
            let ev = DamageCtx {
                now_ms: self.now,
                attacker: blow.attacker.map_or(NO_ID, |by| by.0),
                target: self.target.0,
                damage,
                spell: self.spell,
                source: blow.source.kind(),
                delivery: delivery_kind(blow.source.delivery()),
                damage_type: damage_type.unwrap_or(UNTYPED),
                lasting_count: count as u8,
                comp_count: comp_rows.len().min(usize::from(u8::MAX)) as u8,
                reserved: 0,
                pad: 0,
            };
            mod_writes.clear();
            hook.on_damage_with_components(
                &ev,
                &views[..count],
                &comp_rows,
                &mut acc,
                &mut mod_writes,
            );
            acc = acc.bounded();
            if let Some(out_writes) = self.writes.as_deref_mut() {
                for write in mod_writes.drain(..) {
                    out_writes.push((key.mod_index, write));
                }
            }
        }
        (acc.scaled(damage), acc.status())
    }
}

/// The hooks' kind of a weapon's delivery.
fn delivery_kind(delivery: Option<Delivery>) -> DeliveryKind {
    match delivery {
        None => DeliveryKind::None,
        Some(Delivery::Unarmed) => DeliveryKind::Unarmed,
        Some(Delivery::Baton) => DeliveryKind::Baton,
        Some(Delivery::Melee) => DeliveryKind::Melee,
        Some(Delivery::Saber(_)) => DeliveryKind::Lightsaber,
        Some(Delivery::Blaster(_)) => DeliveryKind::Blaster,
    }
}

/// What a hook sees of `lasting`.
fn view(lasting: &Lasting) -> LastingView {
    LastingView {
        until: lasting.until,
        by: lasting.by,
        id: lasting.id,
        third: lasting.third,
        spell: lasting.spell,
        amount: lasting.amount,
        modifies: lasting.modifies.index(),
        of: lasting.of,
    }
}

/// Writes the lasting effects running on `effects` at `now` into `into`, in
/// slot order, and returns how many there are.
fn running_views(effects: &Effects, now: u64, into: &mut [LastingView; LASTING_SLOTS]) -> usize {
    let mut count = 0;
    for (slot, lasting) in into.iter_mut().zip(effects.running(now)) {
        *slot = view(lasting);
        count += 1;
    }
    count
}

/// The kinds of lasting effect a mod may put on a character, through a
/// damage hook's status request or a power hook's `AddLasting`, and change
/// through a status hook. They are the plain numbers that the character's
/// sheet adds up, the Force points and vitality over the most, and the
/// effect icon. Every other kind is refused, because it changes a
/// character's faction, a KOTOR state that immunities and feats must be able
/// to refuse, Fury's kill count, or another part of the character that only
/// the engine may set.
pub const MOD_MODIFIES: [Modifies; 14] = [
    Modifies::Ability,
    Modifies::Defence,
    Modifies::Save,
    Modifies::Attack,
    Modifies::Damage,
    Modifies::Resistance,
    Modifies::DamageImmunity,
    Modifies::Speed,
    Modifies::Skill,
    Modifies::ForceResistance,
    Modifies::ForcePoints,
    Modifies::Vitality,
    Modifies::Icon,
    Modifies::Concealment,
];

/// The most Force points or vitality points that one lasting effect of a
/// mod may add over a character's most, in whole points.
pub const MOST_TEMPORARY_POINTS: i16 = 100;

/// The amount a mod's lasting effect of the kind `modifies` keeps when a
/// mod asks for `amount`, or `None` when mods may not use the kind. Force
/// points and vitality are held between 0 and `MOST_TEMPORARY_POINTS`. The
/// other kinds are held within `i16`.
pub fn mod_amount(modifies: Modifies, amount: i32) -> Option<i16> {
    if !MOD_MODIFIES.contains(&modifies) {
        return None;
    }
    let (least, most) = match modifies {
        Modifies::ForcePoints | Modifies::Vitality => (0, MOST_TEMPORARY_POINTS),
        _ => (i16::MIN, i16::MAX),
    };
    Some(amount.clamp(i32::from(least), i32::from(most)) as i16)
}

/// The kind and amount of a lasting effect a mod asks for: the kind's byte
/// `modifies`, `amount` and `duration_ms`. Returns `None` for a kind mods
/// may not use, an unknown byte, or a duration of 0.
pub fn mod_lasting(modifies: u8, amount: i32, duration_ms: u32) -> Option<(Modifies, i16)> {
    let modifies = Modifies::of_index(modifies).filter(|_| duration_ms > 0)?;
    Some((modifies, mod_amount(modifies, amount)?))
}

/// Puts the status a damage hook asked for on `fighter`, applied by `by`
/// at `now`. Its ID is the next of the scripts' effect IDs (`next_effect`),
/// so a script can find and remove it. A request that `mod_lasting` refuses,
/// whose spell row is a first-party Force toggle, or for which no ID is left,
/// is dropped.
pub fn put_status(
    fighter: &mut Fighter,
    status: StatusRequest,
    by: SimId,
    next_effect: &mut EffectIds,
    now: u64,
) {
    if effects::toggled(status.spell).is_some() {
        return;
    }
    let Some((modifies, amount)) = mod_lasting(
        status.modifies,
        i32::from(status.amount),
        status.duration_ms,
    ) else {
        return;
    };
    let Some(id) = next_effect.take() else {
        return;
    };
    effects::add_temporary_points(fighter, modifies, amount);
    let lasting = Lasting {
        modifies,
        amount,
        of: status.of,
        until: now.saturating_add(u64::from(status.duration_ms)),
        spell: status.spell,
        by: by.0,
        id,
        at: now,
        third: 0,
        subtype: Default::default(),
    };
    effects::add(fighter, lasting, now);
}

/// The running lasting effects of one step, gathered for the status hooks.
/// The host gathers the characters in the sim's order (`gather`), runs every
/// hook once on all of them (`run`), and then settles each character that
/// had an entry (`settle`).
#[derive(Default)]
pub struct StatusBatch {
    entries: Vec<StatusEntry>,
    /// For each entry, the bearer's index in the host's list and the
    /// effect's lasting slot.
    places: Vec<(usize, usize)>,
}

/// What the status hooks did to one bearer in one step. `bearer` is its
/// index in the host's list. `delta` is the sum of what every hook wrote
/// for its entries, held within `MOST_STAT_DELTA` each way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ticked {
    pub bearer: usize,
    pub delta: StatDelta,
    entries: std::ops::Range<usize>,
}

impl StatusBatch {
    /// Adds the lasting effects running on `fighter` at `now`, in slot
    /// order. `bearer` is the fighter's index in the host's list and `id`
    /// its ID. The host calls this in the order of its list. A dead
    /// character adds nothing.
    pub fn gather(&mut self, bearer: usize, id: SimId, fighter: &Fighter, now: u64) {
        if !fighter.alive() {
            return;
        }
        for (slot, lasting) in fighter.effects.lasting.iter().enumerate() {
            if let Some(lasting) = lasting.as_ref().filter(|lasting| lasting.until > now) {
                self.entries.push(StatusEntry {
                    slot: view(lasting),
                    bearer: id.0,
                    reserved: 0,
                });
                self.places.push((bearer, slot));
            }
        }
    }

    /// The entries gathered, as the hooks see them.
    pub fn entries(&self) -> &[StatusEntry] {
        &self.entries
    }

    /// Runs each hook of `hooks` once on every entry, in the order of the
    /// list, in a step `dt_ms` long that ends at `now`. Returns each bearer
    /// with at least one entry, in the order they were gathered.
    pub fn run(&mut self, hooks: &HookList<dyn StatusEffect>, now: u64, dt_ms: u32) -> Vec<Ticked> {
        let mut out = vec![StatDelta::default(); self.entries.len()];
        let mut total = out.clone();
        for (_key, hook) in hooks.keyed() {
            out.fill(StatDelta::default());
            hook.tick_all(now, dt_ms, &mut self.entries, &mut out);
            for (sum, added) in total.iter_mut().zip(&out) {
                *sum = sum.plus(added.bounded());
            }
        }
        let mut ticked: Vec<Ticked> = Vec::new();
        for (at, (&(bearer, _), added)) in self.places.iter().zip(&total).enumerate() {
            match ticked.last_mut() {
                Some(last) if last.bearer == bearer => {
                    last.delta = last.delta.plus(*added);
                    last.entries.end = at + 1;
                }
                _ => ticked.push(Ticked {
                    bearer,
                    delta: *added,
                    entries: at..at + 1,
                }),
            }
        }
        for one in &mut ticked {
            one.delta = one.delta.bounded();
        }
        ticked
    }

    /// Writes what the hooks changed back to the lasting slots of
    /// `fighter`, the bearer of `ticked`, and moves its vitality and Force
    /// points by `ticked.delta`. Only a slot of a kind that mods may use
    /// (`MOD_MODIFIES`) takes the changes, and a changed amount is held as
    /// `mod_amount` holds it. The points never pass the most (`most`:
    /// vitality and Force points, whole points, of the bearer's sheet at
    /// this moment), and never fall below 1 vitality point or 0 Force
    /// points. Points already past those ends are not moved further past.
    pub fn settle(&self, ticked: &Ticked, fighter: &mut Fighter, most: (u16, u16)) {
        let range = ticked.entries.clone();
        for (entry, &(_, slot)) in self.entries[range.clone()].iter().zip(&self.places[range]) {
            let Some(lasting) = fighter.effects.lasting[slot].as_mut() else {
                continue;
            };
            let Some(amount) = mod_amount(lasting.modifies, i32::from(entry.slot.amount)) else {
                continue;
            };
            if entry.slot.amount != lasting.amount {
                lasting.amount = amount;
            }
            lasting.of = entry.slot.of;
            lasting.third = entry.slot.third;
            lasting.until = entry.slot.until;
        }
        apply_stat_delta(fighter, ticked.delta, most);
    }
}

/// Applies a bounded `StatDelta` to `fighter`'s vitality and Force points
/// using the same floor/ceiling rules as `StatusBatch::settle` (never past
/// `most`, never below 1 vitality point or 0 Force points).
pub fn apply_stat_delta(fighter: &mut Fighter, delta: StatDelta, most: (u16, u16)) {
    let (most_hp, most_fp) = (i32::from(most.0) * 100, i32::from(most.1) * 100);
    let moved = |now: i32, by: i32, most: i32, least: i32| {
        if by > 0 {
            now.saturating_add(by).min(most.max(now))
        } else {
            now.saturating_add(by).max(least.min(now))
        }
    };
    fighter.hp = moved(fighter.hp, delta.vitality, most_hp, 100);
    fighter.fp = moved(fighter.fp, delta.force_points, most_fp, 0);
}

/// Runs each mod's `ComponentTick` hook once per step over its own non-empty
/// component tables in `SimId` order (host-only, Phase 2B.3). Returns summed
/// bounded `StatDelta`s per entity, in ascending `SimId` order.
pub fn run_component_ticks(
    hooks: &HookList<dyn ComponentTick>,
    tables: &mut crate::components::ModComponentTables,
    now: u64,
    dt_ms: u32,
) -> Vec<(SimId, StatDelta)> {
    let mut totals: std::collections::BTreeMap<SimId, StatDelta> =
        std::collections::BTreeMap::new();
    let mut rows_scratch: Vec<ComponentRowMut> = Vec::new();
    let mut deltas_scratch: Vec<StatDelta> = Vec::new();
    for (key, hook) in hooks.keyed() {
        let count = tables.descriptors().len();
        for table_idx in 0..count {
            let (mod_index, local_index, stride) = {
                let d = &tables.descriptors()[table_idx];
                (d.mod_index, d.local_index, d.size.stride())
            };
            if mod_index != key.mod_index || tables.table_len(table_idx) == 0 {
                continue;
            }
            tables.copy_rows_for_tick_into(table_idx, &mut rows_scratch);
            deltas_scratch.clear();
            deltas_scratch.resize(rows_scratch.len(), StatDelta::default());
            hook.tick_component(
                now,
                dt_ms,
                local_index,
                stride,
                &mut rows_scratch,
                &mut deltas_scratch,
            );
            for (row, delta) in rows_scratch.iter().zip(&deltas_scratch) {
                let bounded = delta.bounded();
                if bounded.vitality != 0 || bounded.force_points != 0 {
                    let entry = totals.entry(SimId(row.entity)).or_default();
                    *entry = entry.plus(bounded);
                }
            }
            tables.commit_tick_rows_slice(table_idx, &mut rows_scratch);
        }
    }
    totals
        .into_iter()
        .map(|(id, delta)| (id, delta.bounded()))
        .collect()
}

/// What a power hook sees of `cast`, at `now`.
fn cast_ctx(cast: &Cast, now: u64) -> CastCtx {
    let mut caught = [NO_ID; MOST_CAST_TARGETS];
    for (slot, who) in caught.iter_mut().zip(&cast.caught) {
        *slot = who.0;
    }
    CastCtx {
        now_ms: now,
        at: cast.at,
        caster: cast.caster.0,
        target: cast.target.0,
        caught,
        row: cast.row,
        caught_count: cast.caught.len().min(MOST_CAST_TARGETS) as u16,
    }
}

/// The effect a power hook's command `cmd` asks for and its end, or `None`
/// for a command the host refuses: an unknown kind, a damage type outside
/// the game's 13 rows that is not `UNTYPED`, or a lasting effect that
/// `mod_lasting` refuses. A removal is not an effect and gives `None` too.
fn cmd_effect(cmd: &EffectCmd, now: u64) -> Option<(Effect, Option<u64>)> {
    match CmdKind::of(cmd.kind)? {
        CmdKind::Damage => {
            let typed = usize::from(cmd.damage_type) < crate::combat::sheet::DAMAGE_TYPES;
            if !typed && cmd.damage_type != UNTYPED {
                return None;
            }
            let kind = if typed { 1u16 << cmd.damage_type } else { 0 };
            let amount = cmd.amount.clamp(0, i32::from(u16::MAX)) as u16;
            Some((Effect::Damage { amount, kind }, None))
        }
        CmdKind::AddLasting => {
            let (modifies, amount) = mod_lasting(cmd.modifies, cmd.amount, cmd.duration_ms)?;
            let modifier = Effect::Modifier {
                modifies,
                amount,
                of: cmd.of,
            };
            Some((
                modifier,
                Some(now.saturating_add(u64::from(cmd.duration_ms))),
            ))
        }
        CmdKind::RemoveLasting => None,
        CmdKind::Push => Some((Effect::Pushed { from: None }, None)),
    }
}

/// Runs the power hooks `hooks` on each of `casts`, whose impact scripts
/// have run, at `now`. A cast of a row for which `is_power` is false runs no
/// hook: the casts of items, such as medkits, stims and grenades, are not
/// Force powers. Each hook fills in its own `EffectCmds`, and its commands
/// are taken before the next hook runs. Each command becomes an effect for
/// the next step's pipeline, as a script's effect does (`State::applied`),
/// or a removal (`State::removed`). A command that names a character the
/// cast does not name, or that `cmd_effect` refuses, is dropped. A removal
/// that names the poison ID (`effects::POISON_ID`) or an item energy
/// shield's ID (`items::NO_EFFECT`) is dropped.
pub fn run_power(
    hooks: &HookList<dyn PowerEffect>,
    casts: &[Cast],
    is_power: impl Fn(u16) -> bool,
    state: &mut crate::script::State,
    now: u64,
) {
    for cast in casts.iter().filter(|cast| is_power(cast.row)) {
        let ctx = cast_ctx(cast, now);
        for (_key, hook) in hooks.keyed() {
            let mut out = EffectCmds::default();
            hook.apply(&ctx, &mut out);
            for cmd in out.given().iter().filter(|cmd| ctx.names(cmd.who)) {
                if CmdKind::of(cmd.kind) == Some(CmdKind::RemoveLasting) {
                    if matches!(cmd.id, effects::POISON_ID | items::NO_EFFECT) {
                        continue;
                    }
                    let after = state.applied.len() as u32;
                    state.removed.push((cmd.who, Some(cmd.id), after));
                    continue;
                }
                let Some((effect, until)) = cmd_effect(cmd, now) else {
                    continue;
                };
                let Some(id) = state.next_effect.take() else {
                    continue;
                };
                state.applied.push(Applied {
                    target: ObjectId(cmd.who),
                    by: cast.caster,
                    effect,
                    until,
                    spell: cast.row,
                    id,
                    at: None,
                    save: None,
                    laid: false,
                });
            }
        }
    }
}

/// Runs predicted per-tick `MotionHook`s for one actor just before
/// `motion::move_body_with_rules` (`world::movement`). Skips each hook on the
/// host when its declared `motion_require_feat` or `motion_require_component`
/// gate is not satisfied, or when the actor is neither player-controlled
/// (`is_seat`) nor present in that mod's `all_peers` component tables.
///
/// Each hook executes in isolation starting from `MotionOut::default()`, and
/// the host deterministically aggregates all hook outputs (summing accelerations
/// and impulses, multiplying permille factors, ORing non-animation flags, and
/// arbitrating animation overrides by `(claim_priority, HookKey)`), clamping
/// once at the end.
#[allow(clippy::too_many_arguments)]
pub fn run_motion_hooks(
    hooks: &Hooks,
    id: crate::snapshot::SimId,
    is_seat: bool,
    is_predict: bool,
    now_ms: u64,
    dt_ms: u32,
    ps: &crate::motion::MotionState,
    cmd: &crate::input::Command,
    feats: &crate::combat::sheet::Rows<8>,
    fp: i32,
    max_fp: i32,
    cc_flags: u16,
    mut ground_normal: impl FnMut() -> [f32; 3],
    components: &mut crate::components::ModComponentTables,
) -> Option<MotionOut> {
    if hooks.motion.is_empty() {
        return None;
    }
    let mut ran = false;
    let mut accel_sum = [0.0f32; 3];
    let mut impulse_sum = [0.0f32; 3];
    let mut grav_prod: i64 = 1000;
    let mut air_prod: u64 = 1000;
    let mut speed_prod: u64 = 1000;
    let mut flags_or: u32 = 0;
    let mut best_legs: Option<(u8, HookKey, u16)> = None;
    let mut best_torso: Option<(u8, HookKey, u16)> = None;
    let mut cached_normal: Option<[f32; 3]> = None;
    let mut comp_writes = Vec::new();
    let mut pending_writes: Vec<(u32, Vec<CompWrite>)> = Vec::new();
    {
        let mut comp_rows = Vec::new();
        for (key, hook) in hooks.motion.keyed() {
            if let Some(req_feat) = hooks.motion_require_feat.get(&key.mod_index)
                && !req_feat.is_some_and(|row| feats.has(row))
            {
                continue;
            }
            components.collect_rows_for_mod(key.mod_index, &[id], true, &mut comp_rows);
            if let Some(&req_comp) = hooks.motion_require_component.get(&key.mod_index)
                && !comp_rows.iter().any(|row| row.comp_index == req_comp)
            {
                continue;
            }
            if !is_seat && comp_rows.is_empty() {
                continue;
            }
            let mut feat_mask = 0u64;
            if let Some(rows) = hooks.mod_feat_rows.get(&key.mod_index) {
                for (bit, &row) in rows.iter().take(64).enumerate() {
                    if let Some(row) = row
                        && feats.has(row)
                    {
                        feat_mask |= 1u64 << bit;
                    }
                }
            }
            let normal = *cached_normal.get_or_insert_with(&mut ground_normal);
            let ctx = MotionCtx {
                struct_size: size_of::<MotionCtx>() as u16,
                comp_offset: size_of::<MotionCtx>() as u16,
                cc_flags,
                motion_flags: ps.flags,
                now_ms,
                mod_inputs: hooks.mod_inputs(key.mod_index, cmd.extra),
                feat_mask,
                origin: ps.origin,
                velocity: ps.velocity,
                view: ps.view,
                ground_normal: normal,
                takeoff_z: ps.takeoff_z,
                gravity: ps.gravity,
                run_speed: ps.run_speed,
                dt_ms,
                entity: id.0,
                fp,
                max_fp,
                buttons: cmd.buttons,
                // A mod sees the official held flags, which fill the low
                // byte (`MotionCtx::holds`). The first-person view's own
                // flags stand above it and are not part of the mods' ABI.
                holds: (cmd.holds & 0xff) as u8,
                grounded: u8::from(ps.ground.is_some()),
                forward: cmd.forward,
                right: cmd.right,
                up: cmd.up,
                comp_count: 0,
                pad: 0,
            };
            let mut single = MotionOut::default();
            comp_writes.clear();
            hook.on_motion(&ctx, is_predict, &comp_rows, &mut single, &mut comp_writes);
            single = single.bounded();
            for axis in 0..3 {
                accel_sum[axis] += single.accel[axis];
                impulse_sum[axis] += single.impulse[axis];
            }
            grav_prod = (grav_prod.saturating_mul(i64::from(single.gravity_permille)) / 1000)
                .clamp(-1_000_000, 1_000_000);
            air_prod = (air_prod.saturating_mul(u64::from(single.air_accel_permille)) / 1000)
                .min(1_000_000);
            speed_prod = (speed_prod.saturating_mul(u64::from(single.max_speed_permille)) / 1000)
                .min(1_000_000);
            flags_or |= single.flags
                & !(motion_out_flags::SET_LEGS_ANIM | motion_out_flags::SET_TORSO_ANIM);
            if single.flags & motion_out_flags::SET_LEGS_ANIM != 0 {
                let candidate = (single.claim_priority, key, single.legs_anim);
                if best_legs.is_none_or(|cur| (candidate.0, candidate.1) >= (cur.0, cur.1)) {
                    best_legs = Some(candidate);
                }
            }
            if single.flags & motion_out_flags::SET_TORSO_ANIM != 0 {
                let candidate = (single.claim_priority, key, single.torso_anim);
                if best_torso.is_none_or(|cur| (candidate.0, candidate.1) >= (cur.0, cur.1)) {
                    best_torso = Some(candidate);
                }
            }
            if !comp_writes.is_empty() {
                pending_writes.push((key.mod_index, std::mem::take(&mut comp_writes)));
            }
            ran = true;
        }
    }
    for (mod_index, writes) in pending_writes {
        components.apply_all_peers_writes(mod_index, id, &writes);
    }
    if !ran {
        return None;
    }
    let mut acc = MotionOut {
        accel: accel_sum,
        impulse: impulse_sum,
        gravity_permille: grav_prod.clamp(
            i64::from(MIN_GRAVITY_PERMILLE),
            i64::from(MAX_GRAVITY_PERMILLE),
        ) as i32,
        air_accel_permille: air_prod.clamp(
            u64::from(MIN_AIR_ACCEL_PERMILLE),
            u64::from(MAX_AIR_ACCEL_PERMILLE),
        ) as u32,
        max_speed_permille: speed_prod.clamp(
            u64::from(MIN_MAX_SPEED_PERMILLE),
            u64::from(MAX_MAX_SPEED_PERMILLE),
        ) as u32,
        flags: flags_or,
        legs_anim: 0,
        torso_anim: 0,
        ..MotionOut::default()
    };
    if let Some((_, _, anim)) = best_legs {
        acc.flags |= motion_out_flags::SET_LEGS_ANIM;
        acc.legs_anim = anim;
    }
    if let Some((_, _, anim)) = best_torso {
        acc.flags |= motion_out_flags::SET_TORSO_ANIM;
        acc.torso_anim = anim;
    }
    acc = acc.bounded();
    (!acc.is_plain()).then_some(acc)
}

/// Runs the `ModAction` hooks belonging to `mod_index` for an `Action::Mod`
/// sent by a seat (`seats.rs`, Phase 2B.2). Returned `EffectCmd`s may target
/// only `actor` or `target`, and are applied through the same `State::applied`
/// / `State::removed` pipeline as `run_power`. Optional actor component writes
/// (`ABI_VERSION >= 5`) are applied to `components`.
#[allow(clippy::too_many_arguments)]
pub fn run_mod_action(
    hooks: &Hooks,
    mod_index: u16,
    tag: u16,
    payload: &[u8],
    actor: ObjectId,
    target: Option<ObjectId>,
    extra: u64,
    state: &mut crate::script::State,
    components: &mut crate::components::ModComponentTables,
    now: u64,
) {
    if hooks.action.is_empty() {
        return;
    }
    let slice = &payload[..payload.len().min(MAX_MOD_ACTION_PAYLOAD)];
    let target_id = target.map_or(NO_ID, |id| id.0);
    let ctx = ActionCtx {
        now_ms: now,
        inputs: hooks.mod_inputs(u32::from(mod_index), extra),
        actor: actor.0,
        target: target_id,
        tag,
        payload_len: slice.len() as u16,
        reserved: 0,
    };
    let actor_sim = crate::snapshot::SimId(actor.0);
    let mut entities = Vec::with_capacity(2);
    entities.push(actor_sim);
    if let Some(tid) = target {
        let tsim = crate::snapshot::SimId(tid.0);
        if tsim != actor_sim {
            entities.push(tsim);
        }
    }
    let mut comp_writes = Vec::new();
    let target_allowed = |who: u32| who == actor.0 || (target_id != NO_ID && who == target_id);
    for (key, hook) in hooks.action.keyed() {
        if key.mod_index != u32::from(mod_index) {
            continue;
        }
        let mut out = EffectCmds::default();
        comp_writes.clear();
        let mut comp_rows = Vec::new();
        components.collect_rows_for_mod(key.mod_index, &entities, false, &mut comp_rows);
        hook.on_action_with_components(&ctx, slice, &comp_rows, &mut out, &mut comp_writes);
        drop(comp_rows);
        if !comp_writes.is_empty() {
            components.apply_writes(key.mod_index, actor_sim, &comp_writes);
        }
        for cmd in out.given().iter().filter(|cmd| target_allowed(cmd.who)) {
            if CmdKind::of(cmd.kind) == Some(CmdKind::RemoveLasting) {
                if matches!(cmd.id, effects::POISON_ID | items::NO_EFFECT) {
                    continue;
                }
                let after = state.applied.len() as u32;
                state.removed.push((cmd.who, Some(cmd.id), after));
                continue;
            }
            let Some((effect, until)) = cmd_effect(cmd, now) else {
                continue;
            };
            let Some(id) = state.next_effect.take() else {
                continue;
            };
            state.applied.push(Applied {
                target: ObjectId(cmd.who),
                by: actor,
                effect,
                until,
                spell: u16::MAX,
                id,
                at: None,
                save: None,
                laid: false,
            });
        }
    }
}

/// Runs one `ModAction` hook at `key` with a live ABI v7 [`SimV7Host`]
/// attached, applying component writes and collecting effect commands.
#[allow(clippy::too_many_arguments)]
pub(crate) fn run_one_mod_action_v7(
    hooks: &Hooks,
    key: HookKey,
    hook: &dyn ModAction,
    ctx: &ActionCtx,
    slice: &[u8],
    actor: ObjectId,
    target_id: u32,
    next_effect: &mut EffectIds,
    applied_out: &mut Vec<Applied>,
    removed_out: &mut Vec<(u32, Option<u32>, u32)>,
    host: &mut dyn SimV7Host,
    now: u64,
) {
    let target_allowed = |who: u32| who == actor.0 || (target_id != NO_ID && who == target_id);
    let mut out = EffectCmds::default();
    let mut comp_writes = Vec::new();
    // Gather own-mod component rows for actor & target via `host.read_component`.
    let mut owned_rows: Vec<(u32, u16, Vec<u8>)> = Vec::new();
    for desc in hooks
        .components
        .iter()
        .filter(|d| d.mod_index == key.mod_index)
    {
        for &eid in &[actor.0, target_id] {
            if eid == NO_ID || (eid == target_id && target_id == actor.0) {
                continue;
            }
            if let Ok(Some(bytes)) = host.read_component(key.mod_index, eid, desc.local_index) {
                owned_rows.push((eid, desc.local_index, bytes));
            }
        }
    }
    let comp_rows: Vec<CompRowRef<'_>> = owned_rows
        .iter()
        .map(|(entity, comp_index, bytes)| CompRowRef {
            entity: *entity,
            comp_index: *comp_index,
            bytes: bytes.as_slice(),
        })
        .collect();
    hook.on_action_v7(ctx, slice, &comp_rows, &mut out, &mut comp_writes, host);
    for write in &comp_writes {
        match write {
            CompWrite::Set { comp_index, bytes } => {
                let _ = host.write_component(key.mod_index, actor.0, *comp_index, Some(bytes));
            }
            CompWrite::Remove { comp_index } => {
                let _ = host.write_component(key.mod_index, actor.0, *comp_index, None);
            }
        }
    }
    for cmd in out.given().iter().filter(|cmd| target_allowed(cmd.who)) {
        if CmdKind::of(cmd.kind) == Some(CmdKind::RemoveLasting) {
            if matches!(cmd.id, effects::POISON_ID | items::NO_EFFECT) {
                continue;
            }
            let after = applied_out.len() as u32;
            removed_out.push((cmd.who, Some(cmd.id), after));
            continue;
        }
        let Some((effect, until)) = cmd_effect(cmd, now) else {
            continue;
        };
        let Some(id) = next_effect.take() else {
            continue;
        };
        applied_out.push(Applied {
            target: ObjectId(cmd.who),
            by: actor,
            effect,
            until,
            spell: u16::MAX,
            id,
            at: None,
            save: None,
            laid: false,
        });
    }
}

/// Runs `ModAction` hooks belonging to `mod_index` with a live ABI v7
/// [`SimV7Host`] attached (PR 5.2), used by both live `Stage::ModCombat` and
/// zero-dt `Stage::ModPausedActions`.
#[allow(clippy::too_many_arguments)]
pub fn run_mod_action_v7(
    hooks: &Hooks,
    mod_index: u16,
    tag: u16,
    payload: &[u8],
    caller_seat: crate::input::Seat,
    actor: ObjectId,
    target: Option<ObjectId>,
    extra: u64,
    next_effect: &mut EffectIds,
    applied_out: &mut Vec<Applied>,
    removed_out: &mut Vec<(u32, Option<u32>, u32)>,
    host: &mut dyn SimV7Host,
    now: u64,
) {
    if hooks.action.is_empty() {
        return;
    }
    let slice = &payload[..payload.len().min(MAX_MOD_ACTION_PAYLOAD)];
    let target_id = target.map_or(NO_ID, |id| id.0);
    let ctx = ActionCtx {
        now_ms: now,
        inputs: hooks.mod_inputs(u32::from(mod_index), extra),
        actor: actor.0,
        target: target_id,
        tag,
        payload_len: slice.len() as u16,
        reserved: ActionCtx::encode_caller(caller_seat.0, host.is_paused()),
    };
    for (key, hook) in hooks.action.keyed() {
        if key.mod_index != u32::from(mod_index) {
            continue;
        }
        run_one_mod_action_v7(
            hooks,
            key,
            hook,
            &ctx,
            slice,
            actor,
            target_id,
            next_effect,
            applied_out,
            removed_out,
            host,
            now,
        );
    }
}

/// The winning bid of the enemy tactic hooks `hooks` on `view`, of the bids
/// that `accepts` accepts. Each hook's scores are lowered to at most
/// `MOST_BID_PERMILLE` as soon as the hook has run, before `accepts` sees
/// them. The highest score wins. Of bids with the same score, the one from
/// the mod with the lowest load index wins, then the one with the lowest
/// tag, then the one made first.
pub fn best_bid(
    hooks: &HookList<dyn AiTactic>,
    view: &AiView,
    accepts: &dyn Fn(&TacticBid) -> bool,
) -> Option<TacticBid> {
    let mut best: Option<(TacticBid, u32)> = None;
    for (key, hook) in hooks.keyed() {
        let mut out = TacticBids::default();
        hook.score(view, &mut out);
        let out = out.bounded();
        for bid in out.given().iter().filter(|bid| accepts(bid)) {
            let rank = |(bid, mod_index): (TacticBid, u32)| {
                (bid.score_permille, Reverse(mod_index), Reverse(bid.tag))
            };
            if best.is_none_or(|held| rank((*bid, key.mod_index)) > rank(held)) {
                best = Some((*bid, key.mod_index));
            }
        }
    }
    best.map(|(bid, _)| bid)
}

/// The winning bid of the enemy tactic hooks `hooks` on `view` against the
/// engine's own choice `own`. Each side of `own` is whether the choice heals
/// and its score in thousandths. A bid counts only when `option` returns a
/// power the chooser can cast now, `choose::bid_refusal` does not refuse it
/// in `heal_scene`, and `choose::bid_wins` says it replaces `own`. The
/// highest qualifying bid wins, using the tie rules of `best_bid`.
pub fn winning_bid<'o>(
    hooks: &HookList<dyn AiTactic>,
    view: &AiView,
    option: &dyn Fn(u16) -> Option<&'o choose::Option_>,
    heal_scene: &choose::Scene,
    own: Option<(bool, u32)>,
    book: &rules::RuleBook,
) -> Option<TacticBid> {
    let accepts = |bid: &TacticBid| {
        option(bid.row).is_some_and(|option| {
            let heals = option.kind == choose::Kind::Heal;
            choose::bid_refusal(option, heal_scene, bid.score_permille, book).is_none()
                && choose::bid_wins((heals, bid.score_permille), own)
        })
    };
    best_bid(hooks, view, &accepts)
}
