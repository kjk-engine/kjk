//! Sim ABI v7 host runtime: deterministic `"kjk_sim"` query implementation,
//! typed runtime `ModSettings`, validated `SimCmd` executor, and
//! `kjk_combat_tick` / `kjk_on_mode_change` / ABI v7 `kjk_on_action` dispatch
//! (PR 5.2).

use std::cell::OnceCell;
use std::collections::BTreeMap;
use std::sync::Arc;

use bevy_ecs::prelude::*;
use collision::UNIT;
use combat_api::{CombatMode, CombatModeRegistry, CombatWorld, UseItemRequest};
use script_ncs::vm::ObjectId;
use sim_core::hooks::wasm::{
    SIM_ERR_INVALID_CMD, SIM_ERR_NOT_FOUND, SIM_ERR_PAUSED_FORBIDDEN, SIM_ERR_PERMISSION,
};
use sim_core::hooks::{
    CombatSheetView, CombatStepCtx, CombatantEntry, ConsumableEntry, ExtraDamageView,
    ModCombatExchangeEntry, ModCombatLogEntry, ModFloatingFeedbackEntry, ModSettingDefault,
    ModeChangeCtx, NO_ID, OnHitView, RoundAnimResult, ScriptQueueHead, SimActorSummary,
    SimSettingValue, SimV7Host, UNTYPED, ValidatedSimCmd, WeaponView, actor_flags, advance_status,
    blow_flags, cast_flags, cc_flags, combat_ctx_flags, combatant_flags, consumable_flags,
    consumable_kind, exchange_flags, mode_change_flags, nav_flags, pause_flags, relation,
    script_action_kind, script_event_flags, script_event_kind, script_queue_flags, sheet_flags,
    temp_mod_flags, weapon_flags, weapon_flags_ext,
};

use super::{
    Avatar, Clock, Fighting, Hit, Hits, Id, Inputs, Object, Player, PlayerSheet, Progressed,
    RuleBookRes, SeatsHeld, Static,
};
use crate::action::Action;
use crate::combat::damage::{FriendlyFire, PreResolved, Relation, Source};
use crate::combat::effects::{self, ALL_SAVES, Lasting, MOD_ROUND_SPELL, Modifies};
use crate::combat::fighter::{Life, Outcome};
use crate::combat::idle::Acting;
use crate::combat::items::{self, Carried, Shielded};
use crate::combat::passive::{self, Game};
use crate::combat::rounds::{self, Answer, HALF_ROUND_MS, Round, Side as RoundSide};
use crate::combat::sheet::{
    Ability, Blaster, DAMAGE_TYPES, Delivery, SaberShape, Sheet, Weapon, build, feats,
    flags as sheet_fl,
};
use crate::combat::{Fighter, gear, mind};
use crate::hooks::{Hooks, ModNoticeSink, SimModeSpec};
use crate::input::Seat;
use crate::math;
use crate::module::{ObjectData, Side};
use crate::notice::{Notice, Notices};
use crate::script::actions::{
    Action as ScriptAction, Goal, Target as ScriptTarget, Use as ScriptUse,
};
use crate::script::effects::{Hold, blows};
use crate::script::hooks::Hook as ScriptHook;
use crate::script::{Cast, Pending, last};
use crate::snapshot::SimId;

/// Hard cap on per-world buffered mod combat log / feedback / exchange records
/// so callers that do not drain them cannot leak unbounded memory.
const MAX_BUFFERED_MOD_RECORDS: usize = 512;

/// Maximum valid damage value accepted from `SimCmd::DealCombatBlow`.
const MAX_MOD_BLOW_DAMAGE: i32 = 100_000;

/// Maximum duration (ms) accepted for `SimCmd::PlayCombatExchange`.
const MAX_EXCHANGE_DURATION_MS: u32 = 10_000;

/// Default duration (ms) used when `SimCmd::PlayCombatExchange::duration_ms == 0`.
const DEFAULT_EXCHANGE_DURATION_MS: u32 = 1_500;

/// Maximum forward lookahead (ms) accepted for `SimCmd::SetCombatUntil` and
/// `SimCmd::ApplyTempRoundMod::expires_ms`.
const MAX_TEMP_MOD_DURATION_MS: u64 = 120_000;

/// The largest change one `ApplyTempRoundMod` makes to defense, attack,
/// saves or damage.
const MAX_TEMP_MOD_DELTA: i16 = 50;

/// The largest change one `ApplyTempRoundMod` makes to attacks per round.
const MAX_TEMP_ATTACKS_DELTA: i16 = 5;

/// `CREATURE_SIZE_MEDIUM`, the size of a character with no template.
const CREATURE_SIZE_MEDIUM: u8 = 3;

/// The reach in metres of a melee weapon, and of a ranged weapon whose
/// base item gives none (`baseitems.2da` `maxattackrange` 0).
const DEFAULT_MELEE_REACH_M: f32 = 2.0;
const DEFAULT_RANGED_REACH_M: f32 = 20.0;

/// Maximum `ApplyTempRoundMod` shield pool points.
const MAX_TEMP_SHIELD_POINTS: u16 = 500;

/// Per-world combat mode instances instantiated from
/// [`super::Level::combat_modes`], sorted by [`sim_core::hooks::HookKey`].
///
/// Both built-in native modes and WASM Sim ABI v7 mode adapters run through
/// this single list.
#[derive(Resource, Default)]
pub(crate) struct CombatModes {
    entries: Vec<(sim_core::hooks::HookKey, Box<dyn CombatMode>)>,
    mode_change_order: Vec<(sim_core::hooks::HookKey, usize)>,
}

impl CombatModes {
    pub(crate) fn from_registry(registry: &CombatModeRegistry, book: &rules::RuleBook) -> Self {
        Self::from_parts(registry, Vec::new(), book)
    }

    pub(crate) fn from_parts(
        registry: &CombatModeRegistry,
        mut prebuilt: Vec<crate::hooks::InstantiatedCombatMode>,
        book: &rules::RuleBook,
    ) -> Self {
        for entry in registry.entries() {
            if prebuilt.iter().any(|(key, _, _)| *key == entry.key()) {
                continue;
            }
            prebuilt.push((
                entry.key(),
                entry.mode_change_key(),
                entry.instantiate_with_rules(book),
            ));
        }
        prebuilt.sort_by_key(|(key, _, _)| *key);
        let mut entries = Vec::with_capacity(prebuilt.len());
        let mut mode_change_order = Vec::with_capacity(prebuilt.len());
        for (idx, (tick_key, mode_change_key, mode)) in prebuilt.into_iter().enumerate() {
            entries.push((tick_key, mode));
            mode_change_order.push((mode_change_key, idx));
        }
        mode_change_order.sort_by_key(|&(key, _)| key);
        Self {
            entries,
            mode_change_order,
        }
    }

    pub(crate) fn rebuild_with_rules(
        &mut self,
        registry: &CombatModeRegistry,
        keep: Option<&CombatModeRegistry>,
        book: &rules::RuleBook,
    ) {
        let mut mode_change_keys: Vec<Option<sim_core::hooks::HookKey>> =
            vec![None; self.entries.len()];
        for &(mc_key, idx) in &self.mode_change_order {
            mode_change_keys[idx] = Some(mc_key);
        }
        let kept: Vec<_> = std::mem::take(&mut self.entries)
            .into_iter()
            .zip(mode_change_keys)
            .filter(|((key, _), _)| {
                keep.is_some_and(|reg| reg.by_mod_index(key.mod_index).is_some())
            })
            .map(|((tick_key, mode), mc_key)| (tick_key, mc_key.unwrap_or(tick_key), mode))
            .collect();
        *self = Self::from_parts(registry, kept, book);
    }

    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[inline]
    pub(crate) fn entries_mut(&mut self) -> &mut [(sim_core::hooks::HookKey, Box<dyn CombatMode>)] {
        &mut self.entries
    }

    #[inline]
    pub(crate) fn for_each_mode_change_mut(
        &mut self,
        mut visit: impl FnMut(sim_core::hooks::HookKey, &mut dyn CombatMode),
    ) {
        for &(key, idx) in &self.mode_change_order {
            visit(key, self.entries[idx].1.as_mut());
        }
    }
}

/// Tracks active weapon set toggle in box/arena levels without script inventory.
#[derive(Resource, Debug, Clone, Default)]
pub(crate) struct ModWeaponSets(pub BTreeMap<u32, u8>);

/// Runtime typed settings store for all loaded mods (`[settings.<key>]`, PR 5.2).
///
/// Initialized from manifest defaults on `Hooks` (`ModSettingDefault`), and
/// overridable at runtime (e.g. from the Options UI or tests).
#[derive(Resource, Debug, Clone, Default, PartialEq, Eq)]
pub struct ModSettings {
    values: BTreeMap<(u32, String), SimSettingValue>,
    mod_ids: BTreeMap<String, u32>,
}

impl ModSettings {
    /// Builds a fresh settings table populated from `defaults`.
    pub fn from_defaults(defaults: &[ModSettingDefault]) -> Self {
        let mut settings = Self::default();
        settings.apply_defaults(defaults);
        settings
    }

    /// Populates missing keys from `defaults` and records `mod_id -> mod_index`
    /// mappings without clobbering already-overridden values.
    pub fn apply_defaults(&mut self, defaults: &[ModSettingDefault]) {
        for spec in defaults {
            self.mod_ids.insert(spec.mod_id.clone(), spec.mod_index);
            self.values
                .entry((spec.mod_index, spec.key.clone()))
                .or_insert_with(|| spec.default.clone());
        }
    }

    /// Replaces `mod_id -> mod_index` index mappings from `Hooks::mod_ids`.
    pub fn register_mod_ids(&mut self, mod_ids: &BTreeMap<u32, String>) {
        for (&idx, id) in mod_ids {
            self.mod_ids.insert(id.clone(), idx);
        }
    }

    /// Reads the typed value for `(mod_index, key)`.
    pub fn get(&self, mod_index: u32, key: &str) -> Option<&SimSettingValue> {
        self.values.get(&(mod_index, key.to_string()))
    }

    /// Sets a typed setting value by `(mod_index, key)`.
    pub fn set(&mut self, mod_index: u32, key: impl Into<String>, value: SimSettingValue) {
        self.values.insert((mod_index, key.into()), value);
    }

    /// Reads a setting value by `(mod_id, key)` when `mod_id` is registered.
    pub fn get_by_mod_id(&self, mod_id: &str, key: &str) -> Option<&SimSettingValue> {
        let &mod_index = self.mod_ids.get(mod_id)?;
        self.get(mod_index, key)
    }

    /// Sets a setting value by `(mod_id, key)`. Returns `false` if `mod_id` is unknown.
    pub fn set_by_mod_id(&mut self, mod_id: &str, key: &str, value: SimSettingValue) -> bool {
        let Some(&mod_index) = self.mod_ids.get(mod_id) else {
            return false;
        };
        self.set(mod_index, key, value);
        true
    }

    /// All stored `(mod_index, key) -> value` entries in deterministic order.
    pub fn entries(&self) -> &BTreeMap<(u32, String), SimSettingValue> {
        &self.values
    }
}

/// Active ground-nav goals requested by `[sim]` mods via `SimCmd::SetNavGoal`.
///
/// Kept separate from `scripts.state.goals` so `StoryScripts` (which replaces
/// `scripts.state.goals` each tick) never wipes mod-driven navigation goals.
/// Active ground-nav goals requested by `[sim]` mods (`SimCmd::SetNavGoal`).
/// Persisted in [`crate::snapshot::Snapshot::mod_nav_goals`].
#[derive(Resource, Debug, Clone, Default)]
pub(crate) struct ModNavGoals(pub BTreeMap<u32, super::ground_nav::NavGoalEntry>);

impl ModNavGoals {
    pub(crate) fn to_snapshot(&self) -> Vec<(SimId, super::ground_nav::NavGoalEntry)> {
        self.0
            .iter()
            .take(super::ground_nav::MAX_MOD_NAV_GOALS)
            .map(|(&actor, &entry)| (SimId(actor), entry))
            .collect()
    }

    pub(crate) fn from_snapshot(list: &[(SimId, super::ground_nav::NavGoalEntry)]) -> Self {
        Self(
            list.iter()
                .map(|&(actor, entry)| (actor.0, entry))
                .collect(),
        )
    }
}

/// The yaw (degrees) each actor turns to after a `SimCmd::SetNavGoal` with
/// `FACE_TARGET` reached its goal, by actor id (PR 5.7a / Phase C). Each entry
/// records the `owner_mod` that requested it and is persisted in
/// [`crate::snapshot::Snapshot::mod_facing_goals`].
#[derive(Resource, Debug, Clone, Default)]
pub(crate) struct ModFacingGoals(pub BTreeMap<u32, super::ground_nav::FacingGoalEntry>);

impl ModFacingGoals {
    pub(crate) fn to_snapshot(&self) -> Vec<(SimId, super::ground_nav::FacingGoalEntry)> {
        self.0
            .iter()
            .take(super::ground_nav::MAX_MOD_FACING_GOALS)
            .map(|(&actor, &entry)| (SimId(actor), entry))
            .collect()
    }

    pub(crate) fn from_snapshot(list: &[(SimId, super::ground_nav::FacingGoalEntry)]) -> Self {
        Self(
            list.iter()
                .map(|&(actor, entry)| (actor.0, entry))
                .collect(),
        )
    }
}

/// Buffered structured combat log entries emitted by `SimCmd::EmitCombatLog`.
#[derive(Resource, Debug, Clone, Default)]
pub(crate) struct ModCombatLogBuffer(pub Vec<ModCombatLogEntry>);

/// Buffered structured floating feedback events emitted by `SimCmd::EmitFloatingFeedback`.
#[derive(Resource, Debug, Clone, Default)]
pub(crate) struct ModFloatingFeedbackBuffer(pub Vec<ModFloatingFeedbackEntry>);

/// Buffered combat choreography exchanges emitted by `SimCmd::PlayCombatExchange`.
#[derive(Resource, Debug, Clone, Default)]
pub(crate) struct ModCombatExchangeBuffer(pub Vec<ModCombatExchangeEntry>);

/// Tracks the most recent mod-requested tactical pause (`SimCmd::RequestPause`).
#[derive(Resource, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ModPauseState {
    pub owner_mod: Option<u32>,
    pub reason_tag: Option<u16>,
}

impl ModPauseState {
    pub(crate) fn from_snapshot(snap: Option<crate::snapshot::ModPause>) -> Self {
        match snap {
            Some(p) => Self {
                owner_mod: Some(p.owner_mod),
                reason_tag: Some(p.reason_tag),
            },
            None => Self::default(),
        }
    }

    pub(crate) fn to_snapshot(self) -> Option<crate::snapshot::ModPause> {
        Some(crate::snapshot::ModPause {
            owner_mod: self.owner_mod?,
            reason_tag: self.reason_tag?,
        })
    }
}

/// Deterministic snapshot of one character entity for ABI v7 `"kjk_sim"` queries.
struct ActorSnap {
    id: SimId,
    avatar: Option<Seat>,
    is_object: bool,
    pos_m: [f32; 3],
    vel_m: [f32; 3],
    eye_units: [f32; 3],
    chest_units: [f32; 3],
    yaw_deg: f32,
    personal_space_m: f32,
    fighter: Fighter,
    worn: Sheet,
    effective: Sheet,
    facts: Option<Arc<ObjectData>>,
    in_party: bool,
    side: Side,
    creature_model: bool,
    manual_move: bool,
}

impl ActorSnap {
    fn from_world(world: &mut World, now: u64) -> BTreeMap<u32, ActorSnap> {
        let book = Arc::clone(&world.resource::<RuleBookRes>().0);
        let lent = super::lent(&world.resource::<super::scripts::Scripts>().state.party);
        let mut map = BTreeMap::new();
        let mut q = world.query::<(
            &Id,
            Option<&Avatar>,
            Option<&Object>,
            Option<&Player>,
            &Fighting,
            Option<&PlayerSheet>,
        )>();
        for (id, avatar, object, player, fighting, player_sheet) in q.iter(world) {
            let worn = super::sheet_of(player_sheet, object);
            let effective = effects::sheet_now_with_rules(worn, &fighting.0, now, &book);
            let facts = object.and_then(|o| o.facts.clone());
            let bulk = super::bulk_of(facts.as_deref());
            let (pos_m, vel_m, yaw_deg, eye_units, chest_units) = match player {
                Some(p) => (
                    math::scale(p.0.origin, UNIT),
                    math::scale(p.0.velocity, UNIT),
                    p.0.view[1],
                    mind::eye(&p.0),
                    mind::chest_of(&p.0, bulk),
                ),
                None => ([0.0; 3], [0.0; 3], 0.0, [0.0; 3], [0.0; 3]),
            };
            let personal_space_m = super::movement::personal_space(object).max(0.25);
            let in_party = super::in_party(avatar, &fighting.0);
            let faction = fighting.0.faction.unwrap_or(effective.faction);
            let side = Side {
                id: id.0.0,
                faction,
                party: in_party,
            };
            let creature_model = facts.as_ref().is_some_and(|f| {
                f.strike.is_some() || f.body.as_ref().is_some_and(|b| b.bulk.is_some())
            });
            // The seat whose commands move this body: the companion leading
            // the party answers to the leader's seat, and the leader's own
            // character then answers to none.
            let controlling_seat = super::keyed_by(avatar.map(|a| a.0), id.0, lent);
            let manual_move = controlling_seat.is_some_and(|seat| {
                super::ground_nav::seat_has_manual_movement(world.resource::<super::Inputs>(), seat)
            });
            map.insert(
                id.0.0,
                ActorSnap {
                    id: id.0,
                    avatar: avatar.map(|a| a.0),
                    is_object: object.is_some(),
                    pos_m,
                    vel_m,
                    eye_units,
                    chest_units,
                    yaw_deg,
                    personal_space_m,
                    fighter: fighting.0,
                    worn,
                    effective,
                    facts,
                    in_party,
                    side,
                    creature_model,
                    manual_move,
                },
            );
        }
        map
    }
}

/// Deterministic snapshot of one non-fighting door or placeable entity for
/// ABI v7 `"kjk_sim"` queries (RTwP Bash / Attack on locked doors and hostile
/// placeables). Never included in `list_active_combatants`.
struct ObjectTargetSnap {
    id: SimId,
    entity_index: u32,
    pos_m: [f32; 3],
    facts: Arc<ObjectData>,
    attackable: bool,
    alive: bool,
    hp: i32,
    max_hp: i32,
    faction: u8,
}

impl ObjectTargetSnap {
    fn from_world(world: &mut World) -> BTreeMap<u32, ObjectTargetSnap> {
        let level = world.resource::<Static>().0.clone();
        let mut q = world.query_filtered::<(&Id, &Object), Without<Fighting>>();
        let scripts_state = &world.resource::<super::scripts::Scripts>().state;
        let regard = super::objects::Regard::of(&level, scripts_state);
        let mut map = BTreeMap::new();
        for (id, object) in q.iter(world) {
            let Some(facts) = object.facts.clone() else {
                continue;
            };
            if !matches!(
                facts.kind,
                crate::module::ObjectKind::Door | crate::module::ObjectKind::Placeable
            ) {
                continue;
            }
            let bashable = object.state.bashable(&facts)
                && (facts.kind != crate::module::ObjectKind::Door || object.state.state == 0);
            let attackable = regard.attacks(id.0, &facts, &object.state);
            let alive = !object.state.broken(&facts) && (bashable || attackable);
            let (hp, max_hp) = object
                .state
                .hit_points(&facts)
                .map_or((0, 0), |(now, most)| (now * 100, most * 100));
            let faction = scripts_state
                .factions
                .get(&id.0.0)
                .copied()
                .unwrap_or(facts.faction);
            map.insert(
                id.0.0,
                ObjectTargetSnap {
                    id: id.0,
                    entity_index: object.index,
                    pos_m: facts.position,
                    facts,
                    attackable,
                    alive,
                    hp,
                    max_hp,
                    faction,
                },
            );
        }
        map
    }
}

pub(super) fn collect_door_states(world: &mut World) -> Option<Vec<u8>> {
    let level = world.resource::<Static>().0.clone();
    let mut q = world.query::<&Object>();
    level.states(q.iter(world).map(|object| (object.index, &object.state)))
}

/// One command queued by a combat mode or ABI v7 hook for application after
/// the call returns.
enum QueuedHostCmd {
    Validated(ValidatedSimCmd),
    StartGrenadeThrow {
        actor: u32,
        target: u32,
        item_id: u32,
        spell_row: u16,
        release_ms: u16,
    },
    LobGrenade {
        actor: u32,
        target: u32,
        target_pos_m: [f32; 3],
        spell_row: u16,
    },
}

impl QueuedHostCmd {
    fn pause_safe(&self) -> bool {
        match self {
            Self::Validated(cmd) => cmd.pause_safe(),
            Self::StartGrenadeThrow { .. } | Self::LobGrenade { .. } => false,
        }
    }
}

/// Deterministic `SimV7Host` backed by an authoritative snapshot of the ECS
/// world plus live `ModComponentTables` and `ModKvStore`.
pub(crate) struct WorldSimV7Host<'a> {
    now: u64,
    paused: bool,
    game: Game,
    actors: &'a BTreeMap<u32, ActorSnap>,
    objects: &'a BTreeMap<u32, ObjectTargetSnap>,
    door_states: Option<&'a [u8]>,
    level: &'a super::Level,
    book: &'a rules::RuleBook,
    scripts_state: &'a crate::script::State,
    mod_ids: &'a BTreeMap<u32, String>,
    mod_settings: &'a ModSettings,
    mod_weapon_sets: &'a ModWeaponSets,
    components: &'a mut crate::components::ModComponentTables,
    mod_kv: &'a mut crate::kv::ModKvStore,
    pending_cmds: Vec<(u32, QueuedHostCmd)>,
    /// Seat calling the currently executing `kjk_on_action` hook, if any
    /// (used by [`SimV7Host::may_command`]).
    caller_seat: Option<Seat>,
    /// Entity IDs currently at a Pazaak table (playing or watching) omitted
    /// from `list_active_combatants` during `kjk_combat_tick`.
    pazaak_busy: Vec<u32>,
    /// Lazily built list of all active combatants in deterministic order,
    /// shared by [`SimV7Host::list_active_combatants`] and
    /// [`CombatWorld::combatants`].
    combatants: OnceCell<Vec<CombatantEntry>>,
}

impl<'a> WorldSimV7Host<'a> {
    #[allow(clippy::too_many_arguments)]
    fn new(
        now: u64,
        paused: bool,
        actors: &'a BTreeMap<u32, ActorSnap>,
        objects: &'a BTreeMap<u32, ObjectTargetSnap>,
        door_states: Option<&'a [u8]>,
        level: &'a super::Level,
        book: &'a rules::RuleBook,
        scripts_state: &'a crate::script::State,
        mod_ids: &'a BTreeMap<u32, String>,
        mod_settings: &'a ModSettings,
        mod_weapon_sets: &'a ModWeaponSets,
        components: &'a mut crate::components::ModComponentTables,
        mod_kv: &'a mut crate::kv::ModKvStore,
    ) -> Self {
        Self {
            now,
            paused,
            game: level.game(),
            actors,
            objects,
            door_states,
            level,
            book,
            scripts_state,
            mod_ids,
            mod_settings,
            mod_weapon_sets,
            components,
            mod_kv,
            pending_cmds: Vec::new(),
            caller_seat: None,
            pazaak_busy: Vec::new(),
            combatants: OnceCell::new(),
        }
    }

    fn with_pazaak_busy(mut self, pazaak_busy: Vec<u32>) -> Self {
        self.pazaak_busy = pazaak_busy;
        self.combatants = OnceCell::new();
        self
    }

    fn compute_combatants(&self) -> Vec<CombatantEntry> {
        let mut out = Vec::with_capacity(self.actors.len());
        let anchor = self.party_anchor();
        let lent = super::lent(&self.scripts_state.party);
        let avatars = self.actors.values().map(|a| (a.id, a.avatar));
        for snap in self.actors.values() {
            if self.pazaak_busy.contains(&snap.id.0) {
                continue;
            }
            let mut flags = 0u16;
            if snap.in_party {
                flags |= combatant_flags::PARTY;
            } else if let Some(anchor) = anchor {
                match self.relation_between(anchor, snap) {
                    Relation::Hostile => flags |= combatant_flags::HOSTILE,
                    Relation::Party | Relation::Itself => flags |= combatant_flags::PARTY,
                    Relation::Outsider { .. } => flags |= combatant_flags::NEUTRAL,
                }
            } else {
                flags |= combatant_flags::NEUTRAL;
            }
            match snap.fighter.life {
                Life::Alive => flags |= combatant_flags::ALIVE,
                Life::Downed => flags |= combatant_flags::DOWNED,
                Life::Dead => {}
            }
            if snap.fighter.combat_until > self.now || snap.fighter.target.is_some() {
                flags |= combatant_flags::IN_COMBAT;
            }
            // KOTOR's player controls the party member it leads through, and
            // the game's AI fights with the rest. A companion the player
            // leads is the player's, and the player's own character then
            // fights by the AI.
            if super::scripts::seats::seat_of(snap.id, avatars.clone(), lent).is_some() {
                flags |= combatant_flags::PLAYER_CONTROLLED;
            }
            out.push(CombatantEntry {
                entity_id: snap.id.0,
                side_flags: flags,
                faction: snap.side.faction,
                pad: 0,
            });
        }
        out
    }

    fn combatants_slice(&self) -> &[CombatantEntry] {
        self.combatants.get_or_init(|| self.compute_combatants())
    }

    fn read_component_ref(
        &self,
        mod_index: u32,
        entity_id: u32,
        comp_index: u16,
    ) -> Result<Option<&[u8]>, i32> {
        let Some(table_idx) = self
            .components
            .descriptors()
            .iter()
            .position(|d| d.mod_index == mod_index && d.local_index == comp_index)
        else {
            return Err(SIM_ERR_PERMISSION);
        };
        Ok(self.components.get(table_idx, SimId(entity_id)))
    }

    fn take_cmds(&mut self) -> Vec<(u32, QueuedHostCmd)> {
        std::mem::take(&mut self.pending_cmds)
    }

    fn standing(&self) -> Option<crate::module::Standing<'_>> {
        self.level
            .module()
            .map(|m| m.repute.with(&self.scripts_state.reputation))
    }

    fn relation_between(&self, a: &ActorSnap, b: &ActorSnap) -> Relation {
        crate::module::relation(self.standing(), a.side, b.side)
    }

    fn party_anchor(&self) -> Option<&ActorSnap> {
        self.actors
            .values()
            .find(|a| a.avatar == Some(super::LEADER_SEAT) && !a.is_object)
            .or_else(|| self.actors.values().find(|a| a.in_party))
    }

    fn mod_rng_namespace(&self, mod_index: u32) -> String {
        self.mod_ids
            .get(&mod_index)
            .cloned()
            .unwrap_or_else(|| format!("mod:{mod_index}"))
    }

    fn actor_cc_flags(&self, fighter: &Fighter) -> u32 {
        let mut bits = 0u32;
        if fighter.force.stunned(self.now) {
            match fighter.force.hold {
                Hold::Stun | Hold::DroidStun => bits |= cc_flags::STUNNED,
                Hold::Fear => bits |= cc_flags::FEAR,
                Hold::Paralyze => bits |= cc_flags::PARALYZED,
                Hold::Sleep => bits |= cc_flags::SLEEP,
                Hold::Choke => bits |= cc_flags::CHOKE,
                Hold::Whirlwind => bits |= cc_flags::WHIRLWIND,
                Hold::Ears => bits |= cc_flags::STUNNED,
            }
        }
        if fighter.force.confused_until > self.now {
            bits |= cc_flags::CONFUSED;
        }
        if fighter.saber.floored() {
            bits |= cc_flags::FLOORED;
        }
        if fighter.grapple.is_some() {
            bits |= cc_flags::GRIPPED;
        }
        if fighter.effects.blind(self.now) {
            bits |= cc_flags::BLIND;
        }
        if fighter.effects.slow(self.now) > 0 {
            bits |= cc_flags::SLOWED;
        }
        bits
    }

    fn build_weapon_view(&self, snap: &ActorSnap, sheet: &Sheet, hand: u8) -> WeaponView {
        let Some(mut weapon) = sheet.weapons[usize::from(hand)] else {
            return WeaponView::default();
        };
        // C2: TSL enemy weapon damage dice scaling using stored `spawn_player_level`.
        if !snap.in_party
            && let Some(set) = snap
                .facts
                .as_deref()
                .zip(self.level.scripts())
                .and_then(|(facts, library)| library.experience().balance(facts.multiplier_set))
        {
            let spawn_level = match snap.fighter.spawn_player_level {
                0 => self.scripts_state.pc_level(),
                lvl => i32::from(lvl),
            };
            weapon = set.weapon_with_rules(weapon, spawn_level, self.book);
        }
        let flag = |on: bool, bit: u8| if on { bit } else { 0 };
        let double = weapon.build & build::DOUBLE != 0;
        let wf = weapon_flags::PRESENT
            | flag(weapon.one_handed(), weapon_flags::ONE_HANDED)
            | flag(double, weapon_flags::DOUBLE)
            | flag(
                double || weapon.build & build::SMALL != 0,
                weapon_flags::BALANCED,
            )
            | flag(
                weapon.traits & gear::weapon_traits::KEEN != 0,
                weapon_flags::KEEN,
            )
            | flag(
                weapon.proficiency.is_none_or(|f| sheet.feats.has(f)),
                weapon_flags::PROFICIENT,
            )
            | flag(
                weapon.focus.is_some_and(|f| sheet.feats.has(f)),
                weapon_flags::FOCUS,
            )
            | flag(
                weapon.specialization.is_some_and(|f| sheet.feats.has(f)),
                weapon_flags::SPECIALIZATION,
            );

        let sup_rank = passive::superior_weapon_focus(&sheet.feats, &weapon).clamp(0, 3) as u8;
        let wf_ext = (sup_rank & weapon_flags_ext::SUPERIOR_FOCUS_MASK)
            | flag(weapon.delivery.ranged(), weapon_flags_ext::RANGED)
            | flag(
                matches!(weapon.delivery, Delivery::Saber(_)),
                weapon_flags_ext::LIGHTSABER,
            )
            | flag(
                matches!(weapon.delivery, Delivery::Unarmed),
                weapon_flags_ext::UNARMED,
            )
            | flag(weapon.versus.is_some(), weapon_flags_ext::VERSUS);

        let mut extras = [ExtraDamageView::default(); 3];
        let mut extra_damage_types = 0u16;
        for (slot, extra) in extras.iter_mut().zip(weapon.extras.iter().flatten()) {
            extra_damage_types |= 1u16.checked_shl(u32::from(extra.damage_type)).unwrap_or(0);
            *slot = ExtraDamageView {
                damage_type: extra.damage_type,
                dice: extra.roll.dice,
                die: extra.roll.die,
                bonus: extra.roll.bonus,
            };
        }
        let mut on_hits = [OnHitView::default(); 2];
        for (slot, on_hit) in on_hits.iter_mut().zip(weapon.on_hit.iter().flatten()) {
            *slot = OnHitView {
                present: 1,
                kind: on_hit.kind,
                chance: on_hit.chance,
                seconds: on_hit.seconds,
                dc: on_hit.dc,
                param: on_hit.param,
            };
        }
        let versus = weapon.versus.unwrap_or(gear::Versus::BLANK);
        let versus_race = match versus.against {
            gear::Against::Race(r) => r,
            gear::Against::Side(s) => 128u8.saturating_add(s),
            gear::Against::Type(t) => 192u8.saturating_add(t),
        };

        let non_deflectable = matches!(
            weapon.delivery,
            Delivery::Blaster(
                crate::combat::sheet::Blaster::Ion
                    | crate::combat::sheet::Blaster::Disruptor
                    | crate::combat::sheet::Blaster::Sonic
            )
        );
        let weapon_reserved = u32::from(non_deflectable)
            | (u32::from(sheet.gear.traits & gear::traits::RAPID_SHOT != 0) << 1)
            | (u32::from(sheet.gear.traits & gear::traits::SNIPER != 0) << 2);

        WeaponView {
            base_item: weapon.base_item,
            damage_types: weapon.damage_types,
            range_m: weapon_reach_m(&weapon),
            extra_damage_types,
            versus_race,
            versus_attack: versus.attack,
            versus_damage: versus.damage.bonus,
            dice: weapon.dice,
            die: weapon.die,
            bonus_dice: weapon.bonus_dice,
            bonus_die: weapon.bonus_die,
            damage_bonus: weapon.damage_bonus,
            attack_bonus: weapon.attack_bonus,
            deflect: weapon.deflect,
            crit_threat: weapon.crit_threat,
            crit_mult: weapon.crit_mult,
            delivery: delivery_to_u8(weapon.delivery),
            wield_number: sheet.wield_number(),
            enhancement: weapon.enhancement,
            weapon_flags: wf,
            weapon_flags_ext: wf_ext,
            targeting_rank: passive::targeting_with_rules(&sheet.feats, &weapon, self.book)
                .clamp(0, i32::from(u8::MAX)) as u8,
            massive_dice: weapon.massive.dice,
            massive_die: weapon.massive.die,
            massive_bonus: weapon.massive.bonus.max(0) as u8,
            versus_damage_type: versus.damage_type,
            versus_dice: versus.damage.dice,
            versus_die: versus.damage.die,
            pad: [0; 2],
            extras,
            on_hits,
            reserved: weapon_reserved,
        }
    }
}

impl SimV7Host for WorldSimV7Host<'_> {
    fn is_paused(&self) -> bool {
        self.paused
    }

    fn list_active_combatants(&self, out: &mut Vec<CombatantEntry>) {
        out.clear();
        out.extend_from_slice(self.combatants_slice());
    }

    fn read_actor_summary(&self, entity_id: u32) -> Option<SimActorSummary> {
        let Some(snap) = self.actors.get(&entity_id) else {
            let obj = self.objects.get(&entity_id)?;
            let mut af = actor_flags::OBJECT_TARGET;
            if obj.alive {
                af |= actor_flags::ALIVE;
            } else {
                af |= actor_flags::DEAD;
            }
            if obj.attackable {
                af |= actor_flags::HOSTILE_TO_PARTY;
            }
            if obj.facts.toughness.plot {
                af |= actor_flags::PLOT;
            }
            if obj.facts.toughness.min_one_hp {
                af |= actor_flags::MIN_ONE_HP;
            }
            return Some(SimActorSummary {
                pos_m: obj.pos_m,
                personal_space_m: 0.75,
                entity_id: obj.id.0,
                target_id: NO_ID,
                hp: obj.hp,
                max_hp: obj.max_hp,
                actor_flags: af,
                faction: obj.faction,
                life: if obj.alive { 0 } else { 1 },
                driver_seat: u8::MAX,
                ..SimActorSummary::default()
            });
        };
        let f = &snap.fighter;
        let sheet = &snap.effective;
        let mut af = 0u32;
        match f.life {
            Life::Alive => af |= actor_flags::ALIVE,
            Life::Downed => af |= actor_flags::DOWNED,
            Life::Dead => af |= actor_flags::DEAD,
        }
        if snap.in_party {
            af |= actor_flags::IN_PARTY;
            if self.scripts_state.party.restrict {
                af |= actor_flags::RESTRICTED;
            }
        } else if let Some(anchor) = self.party_anchor()
            && self.relation_between(anchor, snap) == Relation::Hostile
        {
            af |= actor_flags::HOSTILE_TO_PARTY;
        }
        if f.mind.moving || math::flat_length(snap.vel_m) > 0.1 {
            af |= actor_flags::MOVING;
        }
        if snap.manual_move {
            af |= actor_flags::MANUAL_MOVE;
        }
        if f.covert.stealth || f.effects.invisible(self.now).0 {
            af |= actor_flags::STEALTH;
        }
        if snap.creature_model {
            af |= actor_flags::BEAST;
        }
        if sheet.flags & sheet_fl::DROID != 0 {
            af |= actor_flags::DROID;
        }
        if sheet.flags & sheet_fl::PLOT != 0 {
            af |= actor_flags::PLOT;
        }
        if sheet.flags & sheet_fl::MIN_ONE_HP != 0 {
            af |= actor_flags::MIN_ONE_HP;
        }
        if self.scripts_state.party.solo {
            af |= actor_flags::SOLO;
        }
        if f.pack
            .shield
            .is_some_and(|s| s.until > self.now && s.left > 0)
        {
            af |= actor_flags::SHIELD_ACTIVE;
        }
        let lent = super::lent(&self.scripts_state.party);
        let avatars = self.actors.values().map(|a| (a.id, a.avatar));
        let driver_seat =
            super::scripts::seats::seat_of(snap.id, avatars, lent).map_or(u8::MAX, |seat| seat.0);
        let seat_0 = self
            .actors
            .values()
            .find(|a| a.avatar == Some(super::LEADER_SEAT) && !a.is_object)
            .or_else(|| {
                self.actors
                    .values()
                    .find(|a| a.avatar == Some(super::LEADER_SEAT))
            })
            .map(|a| a.id);
        let host_bodies = super::host_bodies(seat_0, lent);
        let obj_id = ObjectId(entity_id);
        if self.scripts_state.talk.conversations.iter().any(|c| {
            c.takes_part(obj_id, host_bodies)
                || c.asker == obj_id
                || (c.party && driver_seat != u8::MAX)
        }) {
            af |= actor_flags::IN_CONVERSATION;
        }
        let main = sheet.main_weapon();
        let off = sheet.weapons[1];
        let queue_len = self
            .scripts_state
            .actions
            .get(&entity_id)
            .map_or(0, |q| q.len().min(usize::from(u16::MAX)) as u16);
        let npc_ai_style = self
            .scripts_state
            .party
            .ai_styles
            .get(&entity_id)
            .copied()
            .unwrap_or(0);
        let weapon_set_active = self.mod_weapon_sets.0.get(&entity_id).copied().unwrap_or(0);
        let max_fp = i32::from(sheet.pool_with_rules(self.book)) * 100;
        Some(SimActorSummary {
            pos_m: snap.pos_m,
            vel_m: snap.vel_m,
            yaw_deg: snap.yaw_deg,
            personal_space_m: snap.personal_space_m,
            combat_until_ms: f.combat_until,
            aware_at_ms: f.mind.aware_at,
            entity_id: snap.id.0,
            target_id: f.target.map_or(NO_ID, |id| id.0),
            hp: f.hp,
            max_hp: i32::from(sheet.max_hp) * 100,
            fp: f.fp,
            max_fp,
            actor_flags: af,
            cc_flags: self.actor_cc_flags(f),
            main_range_m: weapon_reach_m(&main),
            off_range_m: off.map_or(0.0, |w| weapon_reach_m(&w)),
            npc_ai_style,
            faction: snap.side.faction,
            life: match f.life {
                Life::Alive => 0,
                Life::Dead => 1,
                Life::Downed => 2,
            },
            driver_seat,
            weapon_set_active,
            main_delivery: delivery_to_u8(main.delivery),
            off_delivery: off.map_or(0, |w| delivery_to_u8(w.delivery)),
            script_queue_len: queue_len,
            weapon_wait_ms: f.weapon_wait_ms,
            reserved: 0,
        })
    }

    fn read_combat_sheet(&self, entity_id: u32) -> Option<CombatSheetView> {
        let Some(snap) = self.actors.get(&entity_id) else {
            let _obj = self.objects.get(&entity_id)?;
            return Some(CombatSheetView {
                classes: [u8::MAX; 3],
                level_total: 1,
                size: CREATURE_SIZE_MEDIUM,
                armor_dex_cap: u8::MAX,
                sheet_flags: if self.game == Game::Tsl {
                    sheet_flags::TSL
                } else {
                    0
                },
                ..CombatSheetView::default()
            });
        };
        let f = &snap.fighter;
        let sheet = &snap.effective;
        let worn = &snap.worn;

        let abilities = sheet.abilities;
        let ability_mods = std::array::from_fn(|i| {
            sheet
                .modifier(Ability::ALL[i])
                .clamp(i32::from(i8::MIN), i32::from(i8::MAX)) as i8
        });
        let saves = std::array::from_fn(|i| {
            sheet
                .save(i)
                .clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16
        });

        let defense = sheet
            .defence_with_rules(self.book)
            .clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
        let defense_dex = sheet
            .dex_defence()
            .clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
        let defense_effects = f
            .effects
            .sum(Modifies::Defence, self.now)
            .clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
        let defense_base = defense
            .saturating_sub(defense_dex)
            .saturating_sub(defense_effects);

        let shield = f.pack.shield.filter(|s| s.until > self.now && !s.spent());

        let mut classes = [u8::MAX; 3];
        let mut class_levels = [0u8; 3];
        if let Some(career) = self.scripts_state.careers.get(&entity_id) {
            for i in 0..3 {
                if let Some((cls, lvl)) = career.get(i).copied() {
                    classes[i] = cls;
                    class_levels[i] = lvl;
                }
            }
        } else if let Some(facts) = snap.facts.as_deref() {
            for (i, &(cls, lvl)) in facts.classes.iter().take(3).enumerate() {
                classes[i] = cls;
                class_levels[i] = lvl;
            }
        }

        let mut sf = 0u16;
        if f.covert.stealth || f.effects.invisible(self.now).0 {
            sf |= sheet_flags::STEALTH_ACTIVE;
        }
        if passive::evades(&sheet.feats) {
            sf |= sheet_flags::EVASION;
        }
        if sheet.feats.has(feats::UNCANNY_DODGE[0]) || sheet.feats.has(feats::UNCANNY_DODGE[1]) {
            sf |= sheet_flags::UNCANNY_DODGE;
        }
        if f.effects.has(Modifies::AssuredHit, self.now) {
            sf |= sheet_flags::ASSURED_HIT;
        }
        if sheet.feats.has(feats::FINESSE_MELEE_WEAPONS) {
            sf |= sheet_flags::FINESSE_MELEE;
        }
        if sheet.feats.has(feats::FINESSE_LIGHTSABERS) {
            sf |= sheet_flags::FINESSE_LIGHTSABER;
        }
        if passive::finesse(&sheet.feats, &sheet.main_weapon(), self.game) {
            sf |= sheet_flags::WEAPON_FINESSE_VALID;
        }
        if self.game == Game::Tsl {
            sf |= sheet_flags::TSL;
        }
        if shield.is_some_and(|s| s.endless) {
            sf |= sheet_flags::SHIELD_ENDLESS;
        }
        if sheet.flags & crate::combat::sheet::flags::MIGHTY != 0 {
            sf |= sheet_flags::MIGHTY;
        }

        // Compute flanking allies & threatened-by count deterministically.
        let mut threatened_by = 0u8;
        let mut flanking_allies = 0u8;
        for other in self.actors.values() {
            if other.id == snap.id || !other.fighter.alive() {
                continue;
            }
            let dist = math::length(math::sub(other.pos_m, snap.pos_m));
            let rel = self.relation_between(snap, other);
            if rel == Relation::Hostile && dist <= 3.0 {
                threatened_by = threatened_by.saturating_add(1);
            }
        }
        if threatened_by > 0 {
            sf |= sheet_flags::THREATENED;
        }
        if threatened_by >= 2 {
            sf |= sheet_flags::FLANKED;
        }
        // C21: Dual Strike counts any living ally targeting the same foe,
        // with no 3.5 m distance test.
        if let Some(target_id) = f.target
            && let Some(target) = self.actors.get(&target_id.0)
        {
            for other in self.actors.values() {
                if other.id == snap.id || other.id == target.id || !other.fighter.alive() {
                    continue;
                }
                if self.relation_between(snap, other) == Relation::Party
                    && other.fighter.target == Some(target.id)
                {
                    flanking_allies = flanking_allies.saturating_add(1);
                }
            }
        }

        let mut immunity_mask = 0u64;
        for imm in 0..64u8 {
            if f.effects.immune_to(imm, self.now) {
                immunity_mask |= 1u64 << imm;
            }
        }

        let mut damage_resist = [0u8; 13];
        let mut damage_immunity_pct = [0i8; 13];
        let types = DAMAGE_TYPES.min(13);
        damage_resist[..types].copy_from_slice(&sheet.guards.resist[..types]);
        damage_immunity_pct[..types].copy_from_slice(&sheet.guards.immunity[..types]);

        let weapons = [
            self.build_weapon_view(snap, sheet, 0),
            self.build_weapon_view(snap, sheet, 1),
        ];

        // Separate positive/negative accumulators for effect attack & damage
        // bonuses (`Caps`: ±20 / ±36 in K1, ±60 / ±108 in TSL).
        let caps = gear::Caps::of_with_rules(sheet, self.book);
        let attack_effect_mod = i16::from(sheet.attack);
        let (mut atk_pos, mut atk_neg) = (0i32, 0i32);
        let (mut dmg_pos, mut dmg_neg) = (0i32, 0i32);
        for lasting in f.effects.lasting.iter().flatten() {
            if lasting.until <= self.now {
                continue;
            }
            match lasting.modifies {
                Modifies::Attack => {
                    if lasting.amount >= 0 {
                        atk_pos = atk_pos.saturating_add(i32::from(lasting.amount));
                    } else {
                        atk_neg = atk_neg.saturating_add(-i32::from(lasting.amount));
                    }
                }
                Modifies::Damage => {
                    if lasting.amount >= 0 {
                        dmg_pos = dmg_pos.saturating_add(i32::from(lasting.amount));
                    } else {
                        dmg_neg = dmg_neg.saturating_add(-i32::from(lasting.amount));
                    }
                }
                _ => {}
            }
        }
        // Account for non-lasting sheet attack modifiers (battle stim bonus,
        // Slow penalty) that `sheet.attack` carries beyond `Modifies::Attack`.
        let extra_atk = i32::from(sheet.attack) - (atk_pos - atk_neg);
        if extra_atk >= 0 {
            atk_pos = atk_pos.saturating_add(extra_atk);
        } else {
            atk_neg = atk_neg.saturating_add(-extra_atk);
        }
        let damage_effect_mod = (dmg_pos.min(caps.damage.0) - dmg_neg.min(caps.damage.1))
            .clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
        let fr_cap = self.book.force.rolls.resistance_most;
        let fr_inc = f
            .effects
            .lasting
            .iter()
            .flatten()
            .filter(|l| {
                l.until > self.now && l.modifies == Modifies::ForceResistance && l.amount > 0
            })
            .map(|l| i32::from(l.amount))
            .max()
            .unwrap_or(0)
            .min(fr_cap);
        let fr_dec = f
            .effects
            .lasting
            .iter()
            .flatten()
            .filter(|l| {
                l.until > self.now && l.modifies == Modifies::ForceResistance && l.amount < 0
            })
            .map(|l| -i32::from(l.amount))
            .max()
            .unwrap_or(0);
        let fr_base = crate::combat::force::resistance_with_rules(
            sheet.level,
            f.force.absorbing(self.now),
            fr_inc.max(i32::from(sheet.gear.force_resist)),
            self.book,
        );
        let force_resistance = (fr_base - fr_dec).clamp(0, i32::from(u16::MAX)) as u16;
        let base_force_dc =
            crate::combat::force::save_dc_with_rules(sheet, self.book) as i16 as u16;
        // TSL signed PC Charisma modifier for active non-PC party companions.
        let is_pc = sheet.flags & crate::combat::sheet::flags::PLAYER_CHARACTER != 0
            || (snap.avatar == Some(super::LEADER_SEAT) && !snap.is_object);
        let pc_cha_mod: i8 = if self.game == Game::Tsl && snap.in_party && !is_pc {
            self.actors
                .values()
                .find(|a| {
                    a.effective.flags & crate::combat::sheet::flags::PLAYER_CHARACTER != 0
                        || (a.avatar == Some(super::LEADER_SEAT) && !a.is_object)
                })
                .map_or(0, |pc| {
                    pc.effective
                        .modifier(Ability::Charisma)
                        .clamp(i32::from(i8::MIN), i32::from(i8::MAX)) as i8
                })
        } else {
            0
        };
        // TSL non-stacking passive party auras: Crush Opposition III/VI
        // (dark <= dark_most) and Inspire Followers III/VI (light >= light_least).
        let (mut crush_tier, mut inspire_tier) = (0u32, 0u32);
        if self.game == Game::Tsl && snap.in_party {
            let align = &self.book.items.alignment;
            for mate in self.actors.values() {
                if !mate.in_party || !mate.fighter.alive() {
                    continue;
                }
                let powers = &mate.effective.powers;
                let ge = mate.worn.good_evil;
                if ge <= align.dark_most {
                    if powers.has(crate::combat::spells::FORCE_POWER_CRUSH_OPPOSITION_VI) {
                        crush_tier = crush_tier.max(2);
                    } else if powers.has(crate::combat::spells::FORCE_POWER_CRUSH_OPPOSITION_III) {
                        crush_tier = crush_tier.max(1);
                    }
                }
                if ge >= align.light_least {
                    if powers.has(crate::combat::spells::FORCE_POWER_INSPIRE_FOLLOWERS_VI) {
                        inspire_tier = inspire_tier.max(2);
                    } else if powers.has(crate::combat::spells::FORCE_POWER_INSPIRE_FOLLOWERS_III) {
                        inspire_tier = inspire_tier.max(1);
                    }
                }
            }
        }
        let wookiee_bit = u32::from(sheet.feats.has(feats::WOOKIEE_TOUGHNESS[0]));
        let reserved0 = u32::from(base_force_dc)
            | (u32::from(pc_cha_mod as u8) << 16)
            | ((crush_tier & 0x3) << 24)
            | ((inspire_tier & 0x3) << 26)
            | (wookiee_bit << 28);
        let reserved1 = (atk_pos.clamp(0, 0x7FFF) as u32)
            | ((atk_neg.clamp(0, 0x7FFF) as u32) << 15)
            | (1u32 << 30);

        Some(CombatSheetView {
            immunity_mask,
            weapons,
            abilities,
            ability_mods,
            saves,
            defense,
            bab: u16::from(sheet.bab),
            shield_remaining: shield.filter(|s| !s.endless).map_or(0, |s| s.left),
            shield_damage_type_mask: shield.map_or(0, |s| s.types),
            tsl_form: sheet.form,
            attack_effect_mod,
            damage_effect_mod,
            force_resistance,
            classes,
            class_levels,
            damage_resist,
            damage_immunity_pct,
            level_total: sheet.level,
            // A character with no template (a player's body) is medium, as
            // `GetCreatureSize` answers for it.
            size: snap
                .facts
                .as_deref()
                .and_then(|facts| facts.body)
                .map_or(CREATURE_SIZE_MEDIUM, |body| body.size),
            race: sheet.race,
            good_evil: worn.good_evil,
            extra_attacks: f.effects.sum(Modifies::Attacks, self.now).clamp(0, 10) as u8,
            armor_dex_cap: sheet.dex_cap.unwrap_or(u8::MAX),
            sneak_attack_dice: combat_rules::sneak::sneak_attack_dice_classic(&sheet.feats),
            dual_strike_rank: passive::best_tier(&sheet.feats, &feats::DUAL_STRIKE) as u8,
            close_combat_rank: passive::best_tier(&sheet.feats, &feats::CLOSE_COMBAT) as u8,
            twf_rank: passive::best_tier(&sheet.feats, &feats::TWO_WEAPON_FIGHTING) as u8,
            superior_twf_rank: passive::best_tier(&sheet.feats, &feats::SUPERIOR_TWO_WEAPON) as u8,
            dueling_rank: passive::best_tier(&sheet.feats, &feats::DUELING) as u8,
            sheet_flags: sf,
            flanking_allies,
            threatened_by,
            weapon_master_level: sheet.weapon_master_level,
            mastery_mask: sheet.mastery,
            defense_base,
            defense_dex,
            defense_effects,
            shield_vulnerable_mask: shield.map_or(0, |s| s.vulnerable),
            shield_resist: shield.map_or(0, |s| s.resist),
            shield_row: shield.map_or(0, |s| s.row),
            shield_until_ms: shield.map_or(0, |s| s.until),
            reserved: [reserved0, reserved1],
        })
    }

    fn has_feat(&self, entity_id: u32, feat_row: u16) -> Option<bool> {
        let snap = self.actors.get(&entity_id)?;
        Some(snap.effective.knows(feat_row))
    }

    fn has_power(&self, entity_id: u32, spell_row: u16) -> Option<bool> {
        let snap = self.actors.get(&entity_id)?;
        Some(snap.effective.powers.has(spell_row))
    }

    fn query_inventory_consumables(
        &self,
        entity_id: u32,
        kind_filter: u8,
        out: &mut Vec<ConsumableEntry>,
    ) {
        out.clear();
        let Some(snap) = self.actors.get(&entity_id) else {
            return;
        };
        if let Some(library) = self.level.scripts() {
            let catalog = library.items();
            let bag_owner = if snap.in_party { None } else { Some(entity_id) };
            let mut entries = Vec::new();
            for (&item_id, item) in self.scripts_state.items.iter() {
                let Some(facts) = self.scripts_state.item_facts(catalog, &item.template) else {
                    continue;
                };
                if let Some(owner) = bag_owner {
                    if item.holder != owner {
                        continue;
                    }
                } else {
                    let in_party_bag =
                        item.holder == crate::inventory::PARTY && item.slot.is_none();
                    let on_self = item.holder == entity_id;
                    let on_party_bag = item.slot.is_none()
                        && self.actors.get(&item.holder).is_some_and(|a| a.in_party);
                    if !(in_party_bag || on_self || on_party_bag) {
                        continue;
                    }
                }
                let Some((kind, spell_row)) = classify_item_consumable(facts) else {
                    continue;
                };
                if kind == consumable_kind::MINE && item.slot.is_some() {
                    continue;
                }
                let stack_count = if kind == consumable_kind::MINE {
                    item.stack
                } else {
                    item.uses(facts)
                };
                if stack_count == 0 {
                    continue;
                }
                if kind_filter != consumable_kind::ALL && kind != kind_filter {
                    continue;
                }
                let hash = blake3::hash(item.template.as_bytes());
                let label_hash = u32::from_le_bytes(hash.as_bytes()[..4].try_into().unwrap());
                entries.push(ConsumableEntry {
                    item_id,
                    label_hash,
                    spell_row,
                    base_item: facts.base_item,
                    stack_count,
                    kind,
                    dc: 0,
                });
            }
            entries.sort_by_key(|e| e.item_id);
            if !entries.is_empty() {
                out.extend(entries);
                return;
            }
        }
        // Fallback: report `Sheet::items` carried consumables (works in arena/test levels).
        for (slot, carried) in snap.effective.items.iter().enumerate() {
            let Some(carried) = carried else {
                continue;
            };
            if carried.count == 0 {
                continue;
            }
            let kind = match carried.kind() {
                items::Use::Heal { droid: true, .. } => consumable_kind::REPAIR_KIT,
                items::Use::Heal { droid: false, .. } | items::Use::Squad { .. } => {
                    consumable_kind::MEDPAC
                }
                items::Use::Antidote => consumable_kind::ANTIDOTE,
                items::Use::Stim(_) => consumable_kind::STIM,
                items::Use::Shield { .. } => consumable_kind::SHIELD,
                items::Use::Grenade | items::Use::Launcher => consumable_kind::GRENADE,
                items::Use::Activated => consumable_kind::REPAIR_KIT,
            };
            if kind_filter != consumable_kind::ALL && kind != kind_filter {
                continue;
            }
            out.push(ConsumableEntry {
                item_id: 0x8000_0000 | (slot as u32),
                label_hash: u32::from(carried.row),
                spell_row: carried.row,
                base_item: 0,
                stack_count: u16::from(carried.count),
                kind,
                dc: 0,
            });
        }
    }

    fn check_relation(&self, a: u32, b: u32) -> Option<i32> {
        let sa = self.actors.get(&a)?;
        if let Some(sb) = self.actors.get(&b) {
            let code = match self.relation_between(sa, sb) {
                Relation::Itself => relation::ITSELF,
                Relation::Party => relation::PARTY,
                Relation::Hostile => relation::HOSTILE,
                Relation::Outsider { .. } => relation::OUTSIDER,
            };
            return Some(code);
        }
        let obj = self.objects.get(&b)?;
        Some(if obj.attackable {
            relation::HOSTILE
        } else {
            relation::OUTSIDER
        })
    }

    fn has_los(&self, a: u32, b: u32) -> Option<bool> {
        let sa = self.actors.get(&a)?;
        if let Some(sb) = self.actors.get(&b) {
            if sa.id == sb.id {
                return Some(true);
            }
            return Some(
                self.level
                    .sees(self.door_states, sa.eye_units, sb.chest_units),
            );
        }
        let obj = self.objects.get(&b)?;
        let from_m = math::scale(sa.eye_units, UNIT);
        let sees_pt = |pt: [f32; 3]| {
            let tr = self.level.line(self.door_states, from_m, pt);
            (tr.fraction >= 1.0 && !tr.start_solid)
                || (!tr.start_solid && tr.entity == Some(obj.entity_index))
        };
        let center_m = [obj.pos_m[0], obj.pos_m[1], obj.pos_m[2] + 1.0];
        if sees_pt(center_m) {
            return Some(true);
        }
        if let Some(use_pt) = obj.facts.nearest_use_point(sa.pos_m)
            && sees_pt([use_pt[0], use_pt[1], use_pt[2] + 1.0])
        {
            return Some(true);
        }
        Some(false)
    }

    fn has_seen(&self, observer: u32, other: u32) -> Option<bool> {
        if observer == other {
            return Some(true);
        }
        Some(
            self.scripts_state
                .perceived
                .get(&observer)
                .is_some_and(|perceived| perceived.seen.contains(&other)),
        )
    }

    fn distance_m(&self, a: u32, b: u32) -> Option<f32> {
        let sa = self.actors.get(&a)?;
        if let Some(sb) = self.actors.get(&b) {
            return Some(math::length(math::sub(sb.pos_m, sa.pos_m)));
        }
        let obj = self.objects.get(&b)?;
        let d_center = math::length(math::sub(obj.pos_m, sa.pos_m));
        let d_use = obj
            .facts
            .nearest_use_point(sa.pos_m)
            .map_or(d_center, |pt| math::length(math::sub(pt, sa.pos_m)));
        Some(d_center.min(d_use))
    }

    fn query_round_anim(
        &self,
        attacker: u32,
        target: u32,
        feat_row: u16,
        answer: u8,
        variant_seed: u8,
    ) -> Option<RoundAnimResult> {
        let sa = self.actors.get(&attacker)?;
        let is_object_target =
            !self.actors.contains_key(&target) && self.objects.contains_key(&target);
        let dummy_sheet = Sheet::commoner();
        let side_a = RoundSide {
            sheet: &sa.effective,
            creature: sa.creature_model,
        };
        let side_b = if is_object_target {
            RoundSide {
                sheet: &dummy_sheet,
                creature: true,
            }
        } else {
            let sb = self.actors.get(&target).unwrap_or(sa);
            RoundSide {
                sheet: &sb.effective,
                creature: sb.creature_model,
            }
        };
        let round = rounds::round(side_a, side_b);
        let round_kind = match round {
            Round::Choreographed => 0,
            Round::Plain => 1,
            Round::Creature => 2,
        };
        let feat = (feat_row != u16::MAX).then_some(feat_row);
        let answer_kind = match answer {
            0 => Answer::Parry,
            1 => Answer::Dodge,
            _ => Answer::Damage,
        };
        let (swing_row, answer_row, hit_ms) =
            if let Some(table) = self.level.scripts().map(|lib| lib.rounds()) {
                let swing = table
                    .swing((side_a, side_b), feat, |n| (variant_seed % n.max(1)) + 1)
                    .unwrap_or(rounds::NONE);
                let ans = if swing != rounds::NONE && !is_object_target {
                    table
                        .answer(swing, answer_kind, side_b)
                        .unwrap_or(rounds::NONE)
                } else {
                    rounds::NONE
                };
                let hit = if swing != rounds::NONE {
                    table.hit_ms(swing).unwrap_or(HALF_ROUND_MS)
                } else {
                    HALF_ROUND_MS
                };
                (swing, ans, hit)
            } else {
                (rounds::NONE, rounds::NONE, HALF_ROUND_MS)
            };
        let (anim_phase, acting_remaining_ms, acting_row) = match sa.fighter.acting {
            Some(acting) if acting.playing(self.now) => {
                let end = acting.since.saturating_add(u64::from(acting.ms));
                let rem = end.saturating_sub(self.now).min(u64::from(u32::MAX)) as u32;
                let (phase, row) = match blows::of(acting.animation) {
                    Some((blows::SWING, r)) => (1, r),
                    Some((blows::HURT, r)) => (2, r),
                    Some((blows::GUARD, r)) => (3, r),
                    _ => (0, acting.animation),
                };
                (phase, rem, row)
            }
            _ => (0, 0, rounds::NONE),
        };
        Some(RoundAnimResult {
            swing_row,
            answer_row,
            hit_ms,
            round_kind,
            anim_phase,
            acting_remaining_ms,
            acting_row,
            pad: 0,
        })
    }

    fn read_script_queue_head(&self, entity_id: u32) -> Option<ScriptQueueHead> {
        if !self.actors.contains_key(&entity_id) {
            return None;
        }
        let Some(queue) = self.scripts_state.actions.get(&entity_id) else {
            return Some(ScriptQueueHead::default());
        };
        let queue_len = queue.len().min(usize::from(u16::MAX)) as u16;
        let Some(front) = queue.first() else {
            return Some(ScriptQueueHead::default());
        };
        let mut head = ScriptQueueHead {
            target_id: NO_ID,
            target_pos: [0.0; 3],
            param_a: 0,
            param_b: 0,
            spell_or_feat_row: 0,
            queue_len,
            kind: script_action_kind::OTHER,
            flags: 0,
            pad: 0,
            started_ms: front.started_ms.unwrap_or(0),
        };
        if front.started_ms.is_some() {
            head.flags |= script_queue_flags::STARTED;
        }
        match &front.action {
            ScriptAction::Attack { target, passive } => {
                head.kind = script_action_kind::ATTACK;
                head.flags |= script_queue_flags::IS_ATTACK;
                head.target_id = target.0;
                if *passive {
                    head.flags |= script_queue_flags::PASSIVE;
                }
            }
            ScriptAction::Talent { talent, target } => {
                head.flags |= script_queue_flags::IS_TALENT;
                head.target_id = target.0;
                match *talent {
                    ScriptUse::Power(row) => {
                        head.kind = script_action_kind::TALENT_POWER;
                        head.spell_or_feat_row = row;
                    }
                    ScriptUse::Feat(row) => {
                        head.kind = script_action_kind::TALENT_FEAT;
                        head.spell_or_feat_row = row;
                    }
                }
            }
            ScriptAction::Cast {
                row,
                target,
                fake,
                cheat,
            } => {
                head.kind = script_action_kind::CAST;
                head.flags |= script_queue_flags::IS_CAST;
                head.spell_or_feat_row = *row;
                head.param_a = i32::from(*fake);
                head.param_b = i32::from(*cheat);
                fill_script_target(&mut head, target);
            }
            ScriptAction::Move {
                to,
                run,
                range,
                force_ms,
            } => {
                head.kind = script_action_kind::MOVE;
                head.flags |= script_queue_flags::IS_MOVE;
                if *run {
                    head.flags |= script_queue_flags::RUN;
                }
                head.param_a = (*range * 100.0) as i32;
                head.param_b = force_ms.unwrap_or(0) as i32;
                fill_script_target(&mut head, to);
                // A move to an object also gives the point the walk heads
                // for, in metres: the script's route goal (units). Without
                // it a mod that walks the move itself would head for the
                // map's origin.
                if matches!(to, ScriptTarget::Object(_))
                    && let Some(goal) = self.scripts_state.goals.get(&entity_id)
                {
                    head.target_pos = math::scale(goal.point, UNIT);
                }
            }
            ScriptAction::SwitchWeapons => {
                head.kind = script_action_kind::SWITCH_WEAPONS;
                head.flags |= script_queue_flags::IS_SWITCH_WEAPONS;
            }
            ScriptAction::UseObject { object } => {
                head.kind = script_action_kind::USE_OBJECT;
                head.target_id = object.0;
            }
            ScriptAction::Door { door, open } => {
                head.kind = script_action_kind::DOOR;
                head.target_id = door.0;
                head.param_a = i32::from(*open);
            }
            ScriptAction::Bash { door } => {
                head.kind = script_action_kind::ATTACK;
                head.flags |= script_queue_flags::IS_ATTACK;
                head.target_id = door.0;
            }
            _ => {
                head.kind = script_action_kind::OTHER;
            }
        }
        Some(head)
    }

    fn read_component(
        &self,
        mod_index: u32,
        entity_id: u32,
        comp_index: u16,
    ) -> Result<Option<Vec<u8>>, i32> {
        self.read_component_ref(mod_index, entity_id, comp_index)
            .map(|opt| opt.map(<[u8]>::to_vec))
    }

    fn write_component(
        &mut self,
        mod_index: u32,
        entity_id: u32,
        comp_index: u16,
        bytes: Option<&[u8]>,
    ) -> Result<(), i32> {
        let Some(table_idx) = self
            .components
            .descriptors()
            .iter()
            .position(|d| d.mod_index == mod_index && d.local_index == comp_index)
        else {
            return Err(SIM_ERR_PERMISSION);
        };
        // A mod's rows sit on the characters it can see, and nowhere else,
        // so that a guest cannot fill its table with rows for made-up ids.
        if !self.actors.contains_key(&entity_id) {
            return Err(SIM_ERR_NOT_FOUND);
        }
        let Some(bytes) = bytes else {
            self.components.remove(table_idx, SimId(entity_id));
            return Ok(());
        };
        if !self.components.descriptors()[table_idx]
            .size
            .matches_len(bytes.len())
        {
            return Err(SIM_ERR_INVALID_CMD);
        }
        self.components
            .set(table_idx, SimId(entity_id), bytes.to_vec());
        Ok(())
    }

    fn rng_next_u32(&mut self, mod_index: u32) -> u32 {
        let ns = self.mod_rng_namespace(mod_index);
        self.mod_kv.next_rng_u32(&ns)
    }

    fn read_mod_setting(&self, mod_index: u32, key: &str) -> Option<SimSettingValue> {
        self.mod_settings.get(mod_index, key).cloned()
    }

    fn may_command(&self, actor: u32) -> bool {
        let Some(caller) = self.caller_seat else {
            return false;
        };
        let Some(target) = self.actors.get(&actor) else {
            return false;
        };
        let avatars = self.actors.values().map(|a| (a.id, a.avatar));
        let lent = super::lent(&self.scripts_state.party);
        if super::scripts::seats::body_of(caller, avatars.clone(), lent) == Some(SimId(actor)) {
            return true;
        }
        caller == super::LEADER_SEAT
            && target.in_party
            && super::scripts::seats::seat_of(SimId(actor), avatars, lent).is_none()
    }

    fn emit_sim_cmd(&mut self, mod_index: u32, cmd: ValidatedSimCmd) -> Result<(), i32> {
        if self.paused && !cmd.pause_safe() {
            return Err(SIM_ERR_PAUSED_FORBIDDEN);
        }
        if matches!(
            cmd,
            ValidatedSimCmd::RequestPause(c)
                if c.flags & (pause_flags::RESUME | pause_flags::FORCE) != 0
        ) {
            return Err(SIM_ERR_INVALID_CMD);
        }
        self.pending_cmds
            .push((mod_index, QueuedHostCmd::Validated(cmd)));
        Ok(())
    }
}

/// Mode-scoped [`CombatWorld`] view over [`WorldSimV7Host`]. Every query and
/// command delegates to the same implementation used by [`SimV7Host`].
struct WorldCombatWorld<'a, 'b> {
    host: &'a mut WorldSimV7Host<'b>,
    mod_index: u32,
}

impl<'a, 'b> WorldCombatWorld<'a, 'b> {
    fn new(host: &'a mut WorldSimV7Host<'b>, mod_index: u32) -> Self {
        Self { host, mod_index }
    }
}

impl CombatWorld for WorldCombatWorld<'_, '_> {
    fn is_paused(&self) -> bool {
        self.host.is_paused()
    }

    fn combatants(&self) -> &[CombatantEntry] {
        self.host.combatants_slice()
    }

    fn actor_summary(&self, entity: u32) -> Option<SimActorSummary> {
        self.host.read_actor_summary(entity)
    }

    fn combat_sheet(&self, entity: u32) -> Option<CombatSheetView> {
        self.host.read_combat_sheet(entity)
    }

    fn has_feat(&self, entity: u32, feat_row: u16) -> Option<bool> {
        self.host.has_feat(entity, feat_row)
    }

    fn has_power(&self, entity: u32, spell_row: u16) -> Option<bool> {
        self.host.has_power(entity, spell_row)
    }

    fn consumables(&self, entity: u32, kind_filter: u8, out: &mut Vec<ConsumableEntry>) {
        self.host
            .query_inventory_consumables(entity, kind_filter, out);
    }

    fn relation(&self, a: u32, b: u32) -> Option<i32> {
        self.host.check_relation(a, b)
    }

    fn has_los(&self, a: u32, b: u32) -> Option<bool> {
        self.host.has_los(a, b)
    }

    fn has_seen(&self, observer: u32, other: u32) -> Option<bool> {
        self.host.has_seen(observer, other)
    }

    fn distance_m(&self, a: u32, b: u32) -> Option<f32> {
        self.host.distance_m(a, b)
    }

    fn round_anim(
        &self,
        attacker: u32,
        target: u32,
        feat_row: u16,
        answer: u8,
        variant_seed: u8,
    ) -> Option<RoundAnimResult> {
        self.host
            .query_round_anim(attacker, target, feat_row, answer, variant_seed)
    }

    fn script_queue_head(&self, entity: u32) -> Option<ScriptQueueHead> {
        self.host.read_script_queue_head(entity)
    }

    fn read_component_bytes(&self, entity: u32, comp: u16) -> Result<Option<&[u8]>, i32> {
        self.host.read_component_ref(self.mod_index, entity, comp)
    }

    fn write_component_bytes(&mut self, entity: u32, comp: u16, bytes: &[u8]) -> Result<(), i32> {
        self.host
            .write_component(self.mod_index, entity, comp, Some(bytes))
    }

    fn remove_component(&mut self, entity: u32, comp: u16) -> Result<(), i32> {
        self.host
            .write_component(self.mod_index, entity, comp, None)
    }

    fn rng_next_u32(&mut self) -> u32 {
        self.host.rng_next_u32(self.mod_index)
    }

    fn setting(&self, key: &str) -> Option<&SimSettingValue> {
        self.host.mod_settings.get(self.mod_index, key)
    }

    fn may_command(&self, actor: u32) -> bool {
        self.host.may_command(actor)
    }

    fn emit(&mut self, cmd: ValidatedSimCmd) -> Result<(), i32> {
        self.host.emit_sim_cmd(self.mod_index, cmd)
    }

    fn start_grenade_throw(
        &mut self,
        actor: u32,
        target: u32,
        item_id: u32,
        spell_row: u16,
        release_ms: u16,
    ) -> Result<(), i32> {
        if self.host.paused {
            return Err(SIM_ERR_PAUSED_FORBIDDEN);
        }
        self.host.pending_cmds.push((
            self.mod_index,
            QueuedHostCmd::StartGrenadeThrow {
                actor,
                target,
                item_id,
                spell_row,
                release_ms,
            },
        ));
        Ok(())
    }

    fn lob_grenade(
        &mut self,
        actor: u32,
        target: u32,
        target_pos_m: [f32; 3],
        spell_row: u16,
    ) -> Result<(), i32> {
        if self.host.paused {
            return Err(SIM_ERR_PAUSED_FORBIDDEN);
        }
        self.host.pending_cmds.push((
            self.mod_index,
            QueuedHostCmd::LobGrenade {
                actor,
                target,
                target_pos_m,
                spell_row,
            },
        ));
        Ok(())
    }
}

fn fill_script_target(head: &mut ScriptQueueHead, target: &ScriptTarget) {
    match *target {
        ScriptTarget::Object(id) => {
            head.target_id = id.0;
        }
        ScriptTarget::Point(p, _) => {
            head.target_pos = p;
        }
    }
}

fn delivery_to_u8(delivery: Delivery) -> u8 {
    match delivery {
        Delivery::Unarmed => 1,
        Delivery::Baton => 2,
        Delivery::Melee => 3,
        Delivery::Saber(_) => 4,
        Delivery::Blaster(_) => 5,
    }
}

fn u8_to_delivery(code: u8) -> Option<Delivery> {
    match code {
        1 => Some(Delivery::Unarmed),
        2 => Some(Delivery::Baton),
        3 => Some(Delivery::Melee),
        4 => Some(Delivery::Saber(SaberShape::Single)),
        5 => Some(Delivery::Blaster(Blaster::Pistol)),
        _ => None,
    }
}

/// How far `weapon` reaches, in metres. A melee weapon reaches
/// `DEFAULT_MELEE_REACH_M`. A ranged weapon reaches its base item's
/// `maxattackrange`, else K1's value for its row (a weapon built without
/// the table), else `DEFAULT_RANGED_REACH_M`.
fn weapon_reach_m(weapon: &Weapon) -> f32 {
    if !weapon.delivery.ranged() {
        return DEFAULT_MELEE_REACH_M;
    }
    let reach = match weapon.reach_m {
        0 => Weapon::reach_of(weapon.base_item),
        reach => reach,
    };
    if reach > 0 {
        f32::from(reach)
    } else {
        DEFAULT_RANGED_REACH_M
    }
}

fn classify_item_consumable(facts: &crate::inventory::ItemFacts) -> Option<(u8, u16)> {
    if let Some(trap_row) = facts.trap {
        return Some((consumable_kind::MINE, u16::from(trap_row)));
    }
    let spell = facts.spell?.row;
    let kind = match (Carried {
        row: spell,
        count: 1,
    })
    .kind()
    {
        items::Use::Heal { droid: true, .. } => consumable_kind::REPAIR_KIT,
        items::Use::Heal { droid: false, .. } | items::Use::Squad { .. } => consumable_kind::MEDPAC,
        items::Use::Antidote => consumable_kind::ANTIDOTE,
        items::Use::Stim(_) => consumable_kind::STIM,
        items::Use::Shield { .. } => consumable_kind::SHIELD,
        items::Use::Grenade | items::Use::Launcher => consumable_kind::GRENADE,
        items::Use::Activated => consumable_kind::REPAIR_KIT,
    };
    Some((kind, spell))
}

/// Executes a validated batch of `SimCmd`s against the live ECS `world` in
/// deterministic emission order, refusing invalid/dead/out-of-range mutations
/// safely.
fn apply_sim_cmds(world: &mut World, cmds: Vec<(u32, QueuedHostCmd)>, now: u64, paused: bool) {
    if cmds.is_empty() {
        return;
    }
    let seat_count = world.resource::<SeatsHeld>().0;
    let mut notice_sink = ModNoticeSink::new();
    let mut actors_by_id: BTreeMap<u32, Entity> = world
        .query::<(Entity, &Id)>()
        .iter(world)
        .map(|(e, id)| (id.0.0, e))
        .collect();

    for (mod_index, cmd) in cmds {
        if paused && !cmd.pause_safe() {
            continue;
        }
        let cmd = match cmd {
            QueuedHostCmd::Validated(cmd) => cmd,
            QueuedHostCmd::StartGrenadeThrow {
                actor,
                target,
                item_id,
                spell_row,
                release_ms,
            } => {
                exec_start_grenade_throw(
                    world,
                    &actors_by_id,
                    actor,
                    target,
                    item_id,
                    spell_row,
                    release_ms,
                    now,
                );
                continue;
            }
            QueuedHostCmd::LobGrenade {
                actor,
                target,
                target_pos_m,
                spell_row,
            } => {
                exec_lob_grenade(
                    world,
                    &actors_by_id,
                    actor,
                    target,
                    target_pos_m,
                    spell_row,
                    now,
                );
                continue;
            }
        };
        match cmd {
            ValidatedSimCmd::DealCombatBlow(c) => {
                exec_deal_combat_blow(world, &actors_by_id, c);
            }
            ValidatedSimCmd::PlayCombatExchange(c) => {
                exec_play_combat_exchange(world, &actors_by_id, mod_index, c, now);
            }
            ValidatedSimCmd::StartCastPower(c) => {
                exec_start_cast_power(world, &actors_by_id, c, now);
            }
            ValidatedSimCmd::UseConsumable(c) => {
                exec_use_consumable(world, &actors_by_id, c);
            }
            ValidatedSimCmd::LayMine(c) => {
                exec_lay_mine(world, &actors_by_id, c, now);
            }
            ValidatedSimCmd::SetNavGoal(c) => {
                exec_set_nav_goal(world, &actors_by_id, mod_index, c);
            }
            ValidatedSimCmd::CancelNavGoal(c) => {
                world.resource_mut::<ModNavGoals>().0.remove(&c.actor);
                world.resource_mut::<ModFacingGoals>().0.remove(&c.actor);
                if let Some(&entity) = actors_by_id.get(&c.actor)
                    && let Some(mut fighting) = world.entity_mut(entity).get_mut::<Fighting>()
                {
                    fighting.0.mind.walker = None;
                }
            }
            ValidatedSimCmd::ForceLeap(c) => {
                super::ground_nav::start_force_leap(world, &actors_by_id, mod_index, c, now);
            }
            ValidatedSimCmd::AdvanceScriptAction(c) => {
                exec_advance_script_action(world, c);
            }
            ValidatedSimCmd::FireScriptEvent(c) => {
                exec_fire_script_event(world, &actors_by_id, c);
            }
            ValidatedSimCmd::SetFighterTarget(c) => {
                exec_set_fighter_target(world, &actors_by_id, c);
            }
            ValidatedSimCmd::SetCombatUntil(c) => {
                if let Some(&entity) = actors_by_id.get(&c.actor) {
                    let clamped = c.until_ms.min(now.saturating_add(MAX_TEMP_MOD_DURATION_MS));
                    if let Some(mut fighting) = world.entity_mut(entity).get_mut::<Fighting>()
                        && fighting.0.alive()
                    {
                        fighting.0.combat_until = clamped;
                    }
                    if clamped > now {
                        ready_weapon_for_combat(world, entity);
                    }
                }
            }
            ValidatedSimCmd::SwitchWeaponSet(c) => {
                exec_switch_weapon_set(world, &actors_by_id, c, now);
            }
            ValidatedSimCmd::ApplyTempRoundMod(c) => {
                exec_apply_temp_round_mod(world, &actors_by_id, mod_index, c, now);
            }
            ValidatedSimCmd::EmitCombatLog(c) => {
                let entry = ModCombatLogEntry {
                    mod_index: mod_index.min(u32::from(u16::MAX)) as u16,
                    at_ms: now,
                    category: c.category,
                    actor: c.actor,
                    target: c.target,
                    strref_or_key: c.strref_or_key,
                    args: c.args,
                };
                push_capped(
                    &mut world.resource_mut::<ModCombatLogBuffer>().0,
                    entry,
                    MAX_BUFFERED_MOD_RECORDS,
                );
                let mut payload = Vec::with_capacity(40);
                payload.extend_from_slice(&c.category.to_le_bytes());
                payload.extend_from_slice(&c.actor.to_le_bytes());
                payload.extend_from_slice(&c.target.to_le_bytes());
                payload.extend_from_slice(&c.strref_or_key.to_le_bytes());
                for arg in c.args {
                    payload.extend_from_slice(&arg.to_le_bytes());
                }
                notice_sink.push(
                    None,
                    mod_index.min(u32::from(u16::MAX)) as u16,
                    sim_core::hooks::MOD_NOTICE_TAG_COMBAT_LOG,
                    payload,
                    seat_count,
                );
            }
            ValidatedSimCmd::EmitFloatingFeedback(c) => {
                let entry = ModFloatingFeedbackEntry {
                    mod_index: mod_index.min(u32::from(u16::MAX)) as u16,
                    at_ms: now,
                    entity: c.entity,
                    feedback_kind: c.feedback_kind,
                    value: c.value,
                    strref_or_key: c.strref_or_key,
                };
                push_capped(
                    &mut world.resource_mut::<ModFloatingFeedbackBuffer>().0,
                    entry,
                    MAX_BUFFERED_MOD_RECORDS,
                );
                if c.strref_or_key != 0 {
                    let mut prog = world.resource_mut::<Progressed>();
                    Arc::make_mut(&mut prog.0)
                        .feedback
                        .push(crate::snapshot::Feedback {
                            over: c.entity,
                            strref: c.strref_or_key,
                            at_ms: now,
                        });
                }
                let mut payload = Vec::with_capacity(14);
                payload.extend_from_slice(&c.entity.to_le_bytes());
                payload.extend_from_slice(&c.feedback_kind.to_le_bytes());
                payload.extend_from_slice(&c.value.to_le_bytes());
                payload.extend_from_slice(&c.strref_or_key.to_le_bytes());
                notice_sink.push(
                    None,
                    mod_index.min(u32::from(u16::MAX)) as u16,
                    sim_core::hooks::MOD_NOTICE_TAG_FLOATING_FEEDBACK,
                    payload,
                    seat_count,
                );
            }
            ValidatedSimCmd::RequestPause(c) => {
                exec_request_pause(world, mod_index, c, &mut notice_sink, seat_count);
            }
            ValidatedSimCmd::EmitModNotice { header, payload } => {
                let seat = if header.seat == u8::MAX {
                    None
                } else {
                    Some(Seat(header.seat))
                };
                notice_sink.push(
                    seat,
                    mod_index.min(u32::from(u16::MAX)) as u16,
                    header.tag,
                    payload,
                    seat_count,
                );
            }
        }
        // Keep `actors_by_id` valid if anything ever despawned (none of the cmds despawn).
        let _ = &mut actors_by_id;
    }

    let emitted = notice_sink.drain();
    if !emitted.is_empty() {
        let mut notices = world.resource_mut::<Notices>();
        for (seat, mn) in emitted {
            notices.0.push((seat, Notice::Mod(mn)));
        }
    }
}

fn push_capped<T>(buf: &mut Vec<T>, item: T, cap: usize) {
    if buf.len() >= cap {
        buf.remove(0);
    }
    buf.push(item);
}

/// Buffers a combat exchange record for the mods, dropping the oldest once
/// the buffer has `MAX_BUFFERED_MOD_RECORDS` entries.
pub(super) fn push_capped_exchange(
    buf: &mut Vec<ModCombatExchangeEntry>,
    entry: ModCombatExchangeEntry,
) {
    push_capped(buf, entry, MAX_BUFFERED_MOD_RECORDS);
}

/// Unholsters `entity`'s weapon (`Sheath::Fight`) and ignites its lightsaber
/// when entering or executing combat via Sim ABI v7 commands.
pub(crate) fn ready_weapon_for_combat(world: &mut World, entity: Entity) {
    let sheet = super::sheet_of(
        world.get::<PlayerSheet>(entity),
        world.get::<Object>(entity),
    );
    let has_saber = sheet
        .weapons
        .iter()
        .flatten()
        .any(|w| matches!(w.delivery, crate::combat::sheet::Delivery::Saber(_)));
    if let Some(mut fighting) = world.entity_mut(entity).get_mut::<Fighting>()
        && fighting.0.alive()
    {
        if matches!(
            fighting.0.sheath,
            crate::combat::Sheath::Holstered | crate::combat::Sheath::Holstering
        ) {
            fighting.0.sheath = crate::combat::Sheath::Fight;
        }
        if has_saber {
            fighting.0.saber.on = true;
        }
    }
}

fn exec_deal_combat_blow(
    world: &mut World,
    actors: &BTreeMap<u32, Entity>,
    c: sim_core::hooks::SimCmdDealCombatBlow,
) {
    let Some(&att_ent) = actors.get(&c.attacker) else {
        return;
    };
    let Some(&tgt_ent) = actors.get(&c.target) else {
        return;
    };
    let Some(att_f) = world.get::<Fighting>(att_ent) else {
        return;
    };
    if !att_f.0.alive() {
        return;
    }
    let is_object_target = if let Some(tgt_f) = world.get::<Fighting>(tgt_ent) {
        if !tgt_f.0.alive() {
            return;
        }
        ready_weapon_for_combat(world, att_ent);
        ready_weapon_for_combat(world, tgt_ent);
        false
    } else if world.get::<Object>(tgt_ent).is_some() {
        ready_weapon_for_combat(world, att_ent);
        true
    } else {
        return;
    };
    let outcome = match c.outcome {
        1 => Outcome::Hit,
        2 => Outcome::Critical,
        3 => Outcome::Automatic,
        4 => Outcome::Parried,
        5 => Outcome::Deflected,
        8 => Outcome::Miss,
        9 => Outcome::Dodged,
        _ => return,
    };
    let landed = matches!(
        outcome,
        Outcome::Hit | Outcome::Critical | Outcome::Automatic
    );
    let damage = if landed {
        c.damage.clamp(0, MAX_MOD_BLOW_DAMAGE)
    } else {
        0
    };
    let damage_type = if c.damage_type == UNTYPED || usize::from(c.damage_type) >= DAMAGE_TYPES {
        None
    } else {
        Some(c.damage_type)
    };
    let point = world.get::<Player>(tgt_ent).map(|p| {
        let bulk = super::object_bulk(world.get::<Object>(tgt_ent));
        mind::chest_of(&p.0, bulk)
    });
    let direction = world
        .get::<Player>(att_ent)
        .zip(world.get::<Player>(tgt_ent))
        .map(|(a, b)| {
            let mut d = math::sub(b.0.origin, a.0.origin);
            let _ = math::normalize(&mut d);
            d
        });
    // For doors and placeables, leave `mitigated = false` so `world::objects`
    // applies object hardness, lightsaber / Door Sabering bypass, and TSL
    // Door Cutting (plasma torch) in one canonical place.
    let mitigated = !is_object_target && (c.flags & blow_flags::MITIGATED != 0);
    let pre = PreResolved {
        damage,
        damage_type,
        delivery: u8_to_delivery(c.delivery),
        outcome,
        weapon_like: c.flags & blow_flags::WEAPON_LIKE != 0,
        triggers_shields: c.flags & blow_flags::TRIGGERS_SHIELDS != 0,
        stages_death: c.flags & blow_flags::STAGES_DEATH != 0,
        scales_difficulty: c.flags & blow_flags::SCALES_DIFFICULTY != 0,
        mitigated,
        shield_drain: if landed { c.shield_drain } else { 0 },
        first_attack: c.flags & blow_flags::FIRST_ATTACK != 0,
        off_hand: c.flags & blow_flags::OFF_HAND != 0,
    };
    world.resource_mut::<Hits>().0.push(Hit {
        attacker: SimId(c.attacker),
        target: SimId(c.target),
        source: Source::PreResolved(pre),
        point,
        direction,
    });
}

fn exec_play_combat_exchange(
    world: &mut World,
    actors: &BTreeMap<u32, Entity>,
    mod_index: u32,
    c: sim_core::hooks::SimCmdPlayCombatExchange,
    now: u64,
) {
    let Some(&att_ent) = actors.get(&c.attacker) else {
        return;
    };
    let att_pos = world.get::<Player>(att_ent).map(|p| p.0.origin);
    let tgt_ent = (c.target != NO_ID)
        .then(|| actors.get(&c.target).copied())
        .flatten();
    let tgt_is_fighting = tgt_ent.is_some_and(|e| world.get::<Fighting>(e).is_some());
    let tgt_pos = tgt_ent.and_then(|e| {
        world.get::<Player>(e).map(|p| p.0.origin).or_else(|| {
            world
                .get::<Object>(e)
                .and_then(|o| o.facts.as_deref())
                .map(|f| math::scale(f.position, 1.0 / UNIT))
        })
    });
    if let (Some(a), Some(b)) = (att_pos, tgt_pos) {
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        if dx * dx + dy * dy > 1e-4 {
            let yaw = math::atan2_deg(dy, dx);
            if let Some(mut p) = world.entity_mut(att_ent).get_mut::<Player>() {
                p.0.view[1] = yaw;
            }
        }
    }
    let duration_ms = if c.duration_ms == 0 {
        DEFAULT_EXCHANGE_DURATION_MS
    } else {
        u32::from(c.duration_ms).min(MAX_EXCHANGE_DURATION_MS)
    };
    if c.swing_row < blows::ROWS
        && let Some(mut fighting) = world.entity_mut(att_ent).get_mut::<Fighting>()
        && fighting.0.alive()
    {
        fighting.0.acting = Some(Acting {
            animation: blows::SWING + c.swing_row,
            since: now,
            ms: duration_ms,
            origin: crate::combat::idle::ActingOrigin::Combat,
        });
    }
    ready_weapon_for_combat(world, att_ent);
    if let Some(tgt_ent) = tgt_ent
        && tgt_is_fighting
    {
        ready_weapon_for_combat(world, tgt_ent);
    }
    // A defender that walks or runs shows no guard or hurt clip, as in
    // KOTOR (`ground_nav::walks_or_runs`). The blow's damage is unchanged.
    if let Some(tgt_ent) = tgt_ent
        && tgt_is_fighting
        && c.answer_row < blows::ROWS
        && !super::ground_nav::walks_or_runs(world, tgt_ent)
        && let Some(mut fighting) = world.entity_mut(tgt_ent).get_mut::<Fighting>()
        && fighting.0.alive()
    {
        let base = if c.flags & exchange_flags::ANSWER_HURT != 0 {
            blows::HURT
        } else {
            blows::GUARD
        };
        let attacking = fighting.0.acting.is_some_and(|a| {
            a.playing(now) && blows::of(a.animation).is_some_and(|(k, _)| k == blows::SWING)
        });
        if !attacking {
            fighting.0.acting = Some(Acting {
                animation: base + c.answer_row,
                since: now,
                ms: duration_ms,
                origin: crate::combat::idle::ActingOrigin::Combat,
            });
        }
    }
    let entry = ModCombatExchangeEntry {
        mod_index: mod_index.min(u32::from(u16::MAX)) as u16,
        at_ms: now,
        attacker: c.attacker,
        target: c.target,
        swing_row: c.swing_row,
        answer_row: c.answer_row,
        hit_ms: c.hit_ms,
        duration_ms: duration_ms.min(u32::from(u16::MAX)) as u16,
        ranged_bolt: c.flags & exchange_flags::RANGED_BOLT != 0,
        bolt_style: c.bolt_style,
        bolt_color: c.bolt_color,
    };
    push_capped(
        &mut world.resource_mut::<ModCombatExchangeBuffer>().0,
        entry,
        MAX_BUFFERED_MOD_RECORDS,
    );

    let tick = world.resource::<Clock>().tick;
    let book = Arc::clone(&world.resource::<RuleBookRes>().0);
    let attacker_grip = super::ground_nav::grip_of_entity(world, att_ent, now, &book);
    let defender_grip = match tgt_ent {
        Some(e) if tgt_is_fighting => super::ground_nav::grip_of_entity(world, e, now, &book),
        Some(_) => super::ground_nav::WeaponGripStyle::Creature,
        None => super::ground_nav::WeaponGripStyle::Unarmed,
    };
    let kind = super::ground_nav::classify_exchange_kind(
        &c,
        attacker_grip,
        defender_grip,
        world
            .resource::<Static>()
            .0
            .scripts()
            .map(|lib| lib.rounds()),
    );
    let mut flags = c.flags;
    if kind == super::ground_nav::CombatExchangeKind::BlasterDeflect {
        flags |= super::ground_nav::EXCHANGE_FLAG_DEFLECTED;
    }
    let replicated = super::ground_nav::CombatExchange {
        exchange_id: 0,
        kind,
        attacker: SimId(c.attacker),
        defender: super::ground_nav::opt_sim_id(c.target),
        swing_row: c.swing_row,
        answer_row: c.answer_row,
        attacker_grip,
        defender_grip,
        start_tick: tick,
        start_ms: now,
        hit_ms: c.hit_ms,
        duration_ms: duration_ms.min(u32::from(u16::MAX)) as u16,
        flags,
        bolt_style: c.bolt_style,
        bolt_color: c.bolt_color,
    };
    world
        .resource_mut::<super::ground_nav::ActiveCombatExchanges>()
        .push(replicated);
}

fn exec_start_cast_power(
    world: &mut World,
    actors: &BTreeMap<u32, Entity>,
    c: sim_core::hooks::SimCmdStartCastPower,
    now: u64,
) {
    let Some(&caster_ent) = actors.get(&c.caster) else {
        return;
    };
    let book = Arc::clone(&world.resource::<RuleBookRes>().0);
    let level = world.resource::<Static>().0.clone();
    let caster_sheet = super::sheet_of(
        world.get::<PlayerSheet>(caster_ent),
        world.get::<Object>(caster_ent),
    );
    let (alive, immobilized, effective_sheet) = {
        let Some(f) = world.get::<Fighting>(caster_ent) else {
            return;
        };
        let eff = effects::sheet_now_with_rules(caster_sheet, &f.0, now, &book);
        let immob = f.0.force.stunned(now) || f.0.saber.floored() || f.0.grapple.is_some();
        (f.0.alive(), immob, eff)
    };
    if !alive || immobilized {
        return;
    }
    let cheat_free = c.flags & cast_flags::CHEAT_FREE != 0;
    if !cheat_free && !effective_sheet.powers.has(c.spell_row) {
        return;
    }
    if !cheat_free
        && level
            .module()
            .is_some_and(|m| m.power_barred(c.spell_row, effective_sheet.gear.force_items))
    {
        return;
    }
    let target_id = if c.target == NO_ID {
        c.caster
    } else {
        c.target
    };
    let is_revitalize = matches!(
        c.spell_row,
        rules::rows::spells::FORCE_POWER_REVITALIZE
            | rules::rows::spells::FORCE_POWER_IMPROVED_REVITALIZE
            | rules::rows::spells::FORCE_POWER_MASTER_REVITALIZE
    );
    // Never start or spend FP for a targeted power onto a dead/missing target
    // (matching KOTOR's ActionCastSpell target validation; Revitalize may
    // still target a downed ally).
    if target_id != c.caster && c.flags & cast_flags::AT_POINT == 0 {
        let target_valid = actors
            .get(&target_id)
            .and_then(|&e| world.get::<Fighting>(e))
            .is_some_and(|f| f.0.alive() || (is_revitalize && f.0.downed()));
        if !target_valid {
            return;
        }
    }
    // Check affordability before starting the conjure animation; FP is spent
    // at the cast point once `conjure_ms` elapses (F8).
    if !cheat_free && let Some(module) = level.module() {
        let in_party = super::in_party(
            world.get::<Avatar>(caster_ent),
            world.get::<Fighting>(caster_ent).map(|f| &f.0).unwrap(),
        );
        let place = world
            .get::<Player>(caster_ent)
            .map_or([0.0; 3], |p| math::scale(p.0.origin, UNIT));
        let shapes = crate::combat::force::Shapes::of(level.scripts().map(|l| &**l));
        if let Some(cost) = module.power_cost_with_rules(
            c.spell_row,
            &effective_sheet,
            in_party,
            place,
            shapes,
            &book,
        ) && cost > 0
        {
            let affordable = world.get::<Fighting>(caster_ent).is_some_and(|f| {
                effects::can_pay_with_rules(
                    &f.0.effects.lasting,
                    (f.0.fp, f.0.hp),
                    cost * 100,
                    now,
                    &book,
                )
            });
            if !affordable {
                return;
            }
        }
    }
    let at = if c.flags & cast_flags::AT_POINT != 0 || c.target == NO_ID {
        c.target_pos
    } else {
        actors
            .get(&target_id)
            .and_then(|&e| world.get::<Player>(e))
            .map_or(c.target_pos, |p| math::scale(p.0.origin, UNIT))
    };
    // Turn the caster to face the spell target (matching KOTOR's ActionCastSpell).
    if target_id != c.caster {
        let caster_pos = world.get::<Player>(caster_ent).map(|p| p.0.origin);
        let tgt_pos = actors
            .get(&target_id)
            .and_then(|&e| world.get::<Player>(e))
            .map(|p| p.0.origin);
        if let (Some(a), Some(b)) = (caster_pos, tgt_pos) {
            let dx = b[0] - a[0];
            let dy = b[1] - a[1];
            if dx * dx + dy * dy > 1e-4 {
                let yaw = math::atan2_deg(dy, dx);
                if let Some(mut p) = world.entity_mut(caster_ent).get_mut::<Player>() {
                    p.0.view[1] = yaw;
                }
            }
        }
    }
    // Only enter/extend combat when targeting a hostile actor or already in
    // combat (casting a friendly self-buff or out-of-combat ally heal/buff
    // stays out of combat).
    let target_is_hostile = target_id != c.caster && {
        let caster_party = super::in_party(
            world.get::<Avatar>(caster_ent),
            world.get::<Fighting>(caster_ent).map(|f| &f.0).unwrap(),
        );
        let target_party = actors.get(&target_id).is_some_and(|&te| {
            world
                .get::<Fighting>(te)
                .is_some_and(|tf| super::in_party(world.get::<Avatar>(te), &tf.0))
        });
        !(caster_party && target_party)
    };
    let hostile_or_in_combat = target_is_hostile || world.resource::<super::InCombat>().0;
    let mut cast_duration_ms = DEFAULT_EXCHANGE_DURATION_MS as u16;
    let mut conjure_ms = 0u16;
    if let Some(mut f) = world.entity_mut(caster_ent).get_mut::<Fighting>() {
        if hostile_or_in_combat {
            f.0.combat_until = f.0.combat_until.max(now + crate::combat::COMBAT_MS);
        }
        // Play the spell's exact `spells.2da` conjure + cast loop clips
        // (e.g. `castout2` + `castoutlp2` for Force Choke / Wound / Kill).
        if let Some(library) = level.scripts() {
            let talent = library.spell(c.spell_row);
            conjure_ms = talent.conjure_ms;
            let ms = match u64::from(talent.cast_ms) {
                0 => book.force.casting.hand_ms,
                ms => ms,
            };
            let total_ms = u32::from(talent.conjure_ms).saturating_add(ms as u32);
            if total_ms > 0 {
                cast_duration_ms = total_ms.min(u32::from(u16::MAX)) as u16;
            }
            let conjured = now + u64::from(talent.conjure_ms);
            let [once, looped] = talent.cast_clips;
            let (first, first_ms) = match (once, looped) {
                (0, 0) => (0, 0),
                (once, 0) => (once, ms),
                (0, looped) => (looped, ms),
                (_, _) if talent.conjure_ms == 0 => (looped, ms),
                (once, _) => (once, u64::from(talent.conjure_ms)),
            };
            if first != 0 {
                f.0.acting = Some(Acting {
                    animation: first,
                    since: now,
                    ms: first_ms as u32,
                    origin: crate::combat::idle::ActingOrigin::Combat,
                });
                f.0.force.cast_loop = (first == once && looped != 0 && first_ms < ms).then_some((
                    looped,
                    conjured,
                    now + ms,
                ));
            }
        }
    }
    let tick = world.resource::<Clock>().tick;
    let attacker_grip = super::ground_nav::grip_of_entity(world, caster_ent, now, &book);
    let defender_grip = actors
        .get(&target_id)
        .copied()
        .map_or(super::ground_nav::WeaponGripStyle::Unarmed, |e| {
            super::ground_nav::grip_of_entity(world, e, now, &book)
        });
    world
        .resource_mut::<super::ground_nav::ActiveCombatExchanges>()
        .push(super::ground_nav::CombatExchange {
            exchange_id: 0,
            kind: super::ground_nav::CombatExchangeKind::ForceCast,
            attacker: SimId(c.caster),
            defender: super::ground_nav::opt_sim_id(c.target),
            swing_row: c.spell_row,
            answer_row: rounds::NONE,
            attacker_grip,
            defender_grip,
            start_tick: tick,
            start_ms: now,
            hit_ms: if conjure_ms > 0 {
                conjure_ms
            } else {
                HALF_ROUND_MS
            },
            duration_ms: cast_duration_ms,
            flags: 0,
            bolt_style: 0,
            bolt_color: 0,
        });
    let pending = crate::combat::force::PendingCast {
        spell_row: c.spell_row,
        flags: c.flags,
        target: SimId(target_id),
        at_bits: [at[0].to_bits(), at[1].to_bits(), at[2].to_bits()],
        due_ms: now + u64::from(conjure_ms),
    };
    if conjure_ms == 0 {
        finish_classic_cast(world, actors, c.caster, caster_ent, pending, now);
    } else if let Some(mut f) = world.entity_mut(caster_ent).get_mut::<Fighting>() {
        f.0.force.pending_cast = Some(pending);
    }
}

/// Completes a Classic power cast at its cast point (F8): re-validates caster
/// and target, spends Force points, and queues the impact script.
fn finish_classic_cast(
    world: &mut World,
    actors: &BTreeMap<u32, Entity>,
    caster_id: u32,
    caster_ent: Entity,
    pending: crate::combat::force::PendingCast,
    now: u64,
) {
    let book = Arc::clone(&world.resource::<RuleBookRes>().0);
    let level = world.resource::<Static>().0.clone();
    let caster_sheet = super::sheet_of(
        world.get::<PlayerSheet>(caster_ent),
        world.get::<Object>(caster_ent),
    );
    let (alive, immobilized, effective_sheet) = {
        let Some(f) = world.get::<Fighting>(caster_ent) else {
            return;
        };
        let eff = effects::sheet_now_with_rules(caster_sheet, &f.0, now, &book);
        let immob = f.0.force.stunned(now) || f.0.saber.floored() || f.0.grapple.is_some();
        (f.0.alive(), immob, eff)
    };
    if !alive || immobilized {
        return;
    }
    let cheat_free = pending.flags & cast_flags::CHEAT_FREE != 0;
    if !cheat_free && !effective_sheet.powers.has(pending.spell_row) {
        return;
    }
    if !cheat_free
        && level
            .module()
            .is_some_and(|m| m.power_barred(pending.spell_row, effective_sheet.gear.force_items))
    {
        return;
    }
    let target_id = pending.target.0;
    let is_revitalize = matches!(
        pending.spell_row,
        rules::rows::spells::FORCE_POWER_REVITALIZE
            | rules::rows::spells::FORCE_POWER_IMPROVED_REVITALIZE
            | rules::rows::spells::FORCE_POWER_MASTER_REVITALIZE
    );
    if target_id != caster_id && pending.flags & cast_flags::AT_POINT == 0 {
        let target_valid = actors
            .get(&target_id)
            .and_then(|&e| world.get::<Fighting>(e))
            .is_some_and(|f| f.0.alive() || (is_revitalize && f.0.downed()));
        if !target_valid {
            return;
        }
    }
    if !cheat_free && let Some(module) = level.module() {
        let in_party = super::in_party(
            world.get::<Avatar>(caster_ent),
            world.get::<Fighting>(caster_ent).map(|f| &f.0).unwrap(),
        );
        let place = world
            .get::<Player>(caster_ent)
            .map_or([0.0; 3], |p| math::scale(p.0.origin, UNIT));
        let shapes = crate::combat::force::Shapes::of(level.scripts().map(|l| &**l));
        if let Some(cost) = module.power_cost_with_rules(
            pending.spell_row,
            &effective_sheet,
            in_party,
            place,
            shapes,
            &book,
        ) && cost > 0
        {
            let paid = world
                .entity_mut(caster_ent)
                .get_mut::<Fighting>()
                .is_some_and(|mut f| effects::pay_with_rules(&mut f.0, cost * 100, now, &book));
            if !paid {
                return;
            }
        }
    }
    let at = if pending.flags & cast_flags::AT_POINT != 0 || target_id == caster_id {
        pending.at()
    } else {
        actors
            .get(&target_id)
            .and_then(|&e| world.get::<Player>(e))
            .map_or(pending.at(), |p| math::scale(p.0.origin, UNIT))
    };
    let cast = Cast {
        caster: ObjectId(caster_id),
        row: pending.spell_row,
        target: ObjectId(target_id),
        at,
        caught: vec![ObjectId(target_id)],
        rolled: Vec::new(),
        from_item: false,
        area_effect: None,
    };
    let to_shaped = match (level.scripts(), level.module()) {
        (Some(library), Some(_)) => {
            let shapes = crate::combat::force::Shapes::of(Some(&**library));
            shapes.of_mod_row(pending.spell_row).is_some()
                && library.impact(pending.spell_row).is_none()
        }
        _ => true,
    };
    if to_shaped {
        world
            .resource_mut::<super::scripts::ShapedCasts>()
            .0
            .push(cast);
    } else {
        world.resource_mut::<super::scripts::Casts>().0.push(cast);
    }
}

/// Spawns a ballistic thrown grenade `Bolt` aimed from the thrower's hand
/// (`sim_world::muzzle`) to the target's live position, falling back to
/// `target_pos_m` when the target is absent or equals the thrower.
#[allow(clippy::too_many_arguments)]
fn spawn_classic_grenade(
    world: &mut World,
    actors: &BTreeMap<u32, Entity>,
    caster_id: u32,
    caster_ent: Entity,
    target_id: u32,
    target_pos_m: [f32; 3],
    spell_row: u16,
    now: u64,
    book: &rules::RuleBook,
) {
    let Some(caster_ps) = world.get::<Player>(caster_ent).map(|p| p.0) else {
        return;
    };
    let target_u = if target_id != caster_id {
        actors
            .get(&target_id)
            .and_then(|&e| world.get::<Player>(e))
            .map_or_else(|| math::scale(target_pos_m, 1.0 / UNIT), |p| p.0.origin)
    } else {
        math::scale(target_pos_m, 1.0 / UNIT)
    };
    let throw_rules = &book.grenades.throw;
    let base = sim_world::muzzle(&caster_ps, throw_rules.muzzle);
    let dx = target_u[0] - base[0];
    let dy = target_u[1] - base[1];
    let dz = target_u[2] - base[2];
    let horiz = (dx * dx + dy * dy).sqrt();
    let g = book.movement.air.gravity;
    let flight_s = (horiz / (throw_rules.speed * 0.85).max(100.0)).clamp(0.20, 1.10);
    let velocity = if horiz > 1.0 {
        [
            dx / flight_s,
            dy / flight_s,
            (dz + 0.5 * g * flight_s * flight_s) / flight_s,
        ]
    } else {
        let (forward, ..) = math::angle_vectors(caster_ps.view);
        let mut v = math::scale(forward, throw_rules.speed * throw_rules.min_strength);
        v[2] += throw_rules.lift;
        v
    };
    let fuse_ms = ((flight_s * 1000.0).ceil() as u64).clamp(150, book.grenades.flight.fuse_ms);
    let weapon = super::sheet_of(
        world.get::<PlayerSheet>(caster_ent),
        world.get::<Object>(caster_ent),
    )
    .main_weapon();
    if let Some(mut f) = world.entity_mut(caster_ent).get_mut::<Fighting>() {
        f.0.pack.last = (spell_row, now);
    }
    let bolt_id = {
        let mut next = world.resource_mut::<super::NextId>();
        let id = next.0;
        next.0 += 1;
        SimId(id)
    };
    world.spawn((
        Id(bolt_id),
        super::Bolt(crate::combat::missiles::Missile {
            owner: SimId(caster_id),
            weapon,
            cadence_ms: 0,
            share: 1000,
            base,
            from_ms: now,
            velocity: velocity.map(f32::round_ties_even),
            half_size: throw_rules.half_size,
            blockable: false,
            until_ms: now + fuse_ms,
            lob: Some(crate::combat::grenades::Lob {
                row: spell_row,
                resting: false,
            }),
            held: None,
            scripted: true,
            power: false,
        }),
    ));
}

/// Fires any Classic split casts whose conjure time has reached `now` (F8),
/// and drops pending casts on dead or immobilized fighters without spending FP.
fn tick_pending_classic_casts(world: &mut World, now: u64) {
    let mut due: Vec<(u32, Entity, crate::combat::force::PendingCast)> = Vec::new();
    {
        let mut query = world.query::<(Entity, &Id, &mut Fighting)>();
        for (entity, id, mut fighting) in query.iter_mut(world) {
            let Some(pending) = fighting.0.force.pending_cast else {
                continue;
            };
            let immob = fighting.0.force.stunned(now)
                || fighting.0.saber.floored()
                || fighting.0.grapple.is_some();
            if !fighting.0.alive() || immob {
                fighting.0.force.pending_cast = None;
            } else if now >= pending.due_ms {
                fighting.0.force.pending_cast = None;
                due.push((id.0.0, entity, pending));
            }
        }
    }
    if due.is_empty() {
        return;
    }
    due.sort_by_key(|(id, _, _)| *id);
    let actors: BTreeMap<u32, Entity> = world
        .query_filtered::<(Entity, &Id), With<Fighting>>()
        .iter(world)
        .map(|(e, id)| (id.0.0, e))
        .collect();
    for (caster_id, caster_ent, pending) in due {
        finish_classic_cast(world, &actors, caster_id, caster_ent, pending, now);
    }
}

/// Deducts one use of `item_id` from inventory or records a synthetic spend,
/// returning the resolved `spells.2da` row on success.
fn deduct_consumable_item(
    world: &mut World,
    actor: u32,
    item_id: u32,
    free: bool,
    mut spell_row: u16,
) -> Option<u16> {
    let synthetic_item = item_id == 0 || (item_id & 0x8000_0000) != 0;
    if !free {
        let level = world.resource::<Static>().0.clone();
        let mut scripts = world.resource_mut::<super::scripts::Scripts>();
        if let Some(template) = scripts
            .state
            .items
            .get(&item_id)
            .map(|i| i.template.clone())
        {
            let cost = level.scripts().and_then(|library| {
                let facts = scripts.state.item_facts(library.items(), &template)?;
                let spell = facts.spell?;
                if spell_row == 0 {
                    spell_row = spell.row;
                }
                Some(spell.cost())
            });
            let remove_item = {
                let mut item = scripts.state.items.get_mut(&item_id)?;
                match cost {
                    Some(crate::inventory::Cost::Free) => false,
                    Some(crate::inventory::Cost::Charges(per_use)) => {
                        let per_use = per_use.max(1);
                        if item.charges < per_use {
                            return None;
                        }
                        item.charges -= per_use;
                        if item.charges == 0 && !item.infinite {
                            if item.stack > 1 {
                                item.stack -= 1;
                                false
                            } else {
                                true
                            }
                        } else {
                            false
                        }
                    }
                    _ => {
                        if item.infinite {
                            false
                        } else if item.stack > 1 {
                            item.stack -= 1;
                            false
                        } else {
                            true
                        }
                    }
                }
            };
            if remove_item {
                scripts.state.items.remove(&item_id);
            }
            scripts.invalidate_goods();
        } else if synthetic_item && spell_row != 0 {
            world
                .resource_mut::<super::scripts::Spent>()
                .0
                .push((SimId(actor), spell_row));
        } else {
            return None;
        }
    }
    Some(spell_row)
}

/// Turns `actor_ent` to face `target_id` when the two positions differ.
fn face_consumable_target(
    world: &mut World,
    actors: &BTreeMap<u32, Entity>,
    actor_id: u32,
    actor_ent: Entity,
    target_id: u32,
) {
    if target_id == actor_id {
        return;
    }
    let actor_pos = world.get::<Player>(actor_ent).map(|p| p.0.origin);
    let tgt_pos = actors
        .get(&target_id)
        .and_then(|&e| world.get::<Player>(e))
        .map(|p| p.0.origin);
    if let (Some(a), Some(b)) = (actor_pos, tgt_pos) {
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        if dx * dx + dy * dy > 1e-4 {
            let yaw = math::atan2_deg(dy, dx);
            if let Some(mut p) = world.entity_mut(actor_ent).get_mut::<Player>() {
                p.0.view[1] = yaw;
            }
        }
    }
}

/// Records one item-use or grenade-throw combat exchange for animation playback.
#[allow(clippy::too_many_arguments)]
fn push_consumable_exchange(
    world: &mut World,
    actors: &BTreeMap<u32, Entity>,
    actor: u32,
    actor_ent: Entity,
    target_raw: u32,
    target_id: u32,
    spell_row: u16,
    is_grenade: bool,
    hit_ms: u16,
    now: u64,
    tick: u64,
) {
    let book = Arc::clone(&world.resource::<RuleBookRes>().0);
    let attacker_grip = super::ground_nav::grip_of_entity(world, actor_ent, now, &book);
    let defender_grip = actors
        .get(&target_id)
        .copied()
        .map_or(super::ground_nav::WeaponGripStyle::Unarmed, |e| {
            super::ground_nav::grip_of_entity(world, e, now, &book)
        });
    let kind = if is_grenade {
        super::ground_nav::CombatExchangeKind::GrenadeThrow
    } else {
        super::ground_nav::CombatExchangeKind::ItemUse
    };
    world
        .resource_mut::<super::ground_nav::ActiveCombatExchanges>()
        .push(super::ground_nav::CombatExchange {
            exchange_id: 0,
            kind,
            attacker: SimId(actor),
            defender: super::ground_nav::opt_sim_id(target_raw),
            swing_row: spell_row,
            answer_row: rounds::NONE,
            attacker_grip,
            defender_grip,
            start_tick: tick,
            start_ms: now,
            hit_ms,
            duration_ms: DEFAULT_EXCHANGE_DURATION_MS as u16,
            flags: 0,
            bolt_style: 0,
            bolt_color: 0,
        });
}

#[allow(clippy::too_many_arguments)]
fn exec_start_grenade_throw(
    world: &mut World,
    actors: &BTreeMap<u32, Entity>,
    actor: u32,
    target: u32,
    item_id: u32,
    spell_row: u16,
    release_ms: u16,
    now: u64,
) {
    let Some(&actor_ent) = actors.get(&actor) else {
        return;
    };
    if !world
        .get::<Fighting>(actor_ent)
        .is_some_and(|f| f.0.alive())
    {
        return;
    }
    let Some(spell_row) = deduct_consumable_item(world, actor, item_id, false, spell_row) else {
        return;
    };
    if spell_row == 0 {
        return;
    }
    let tick = world.resource::<Clock>().tick;
    let target_id = if target == NO_ID { actor } else { target };
    face_consumable_target(world, actors, actor, actor_ent, target_id);
    if let Some(mut f) = world.entity_mut(actor_ent).get_mut::<Fighting>() {
        f.0.combat_until = f.0.combat_until.max(now + crate::combat::COMBAT_MS);
    }
    push_consumable_exchange(
        world, actors, actor, actor_ent, target, target_id, spell_row, true, release_ms, now, tick,
    );
}

fn exec_lob_grenade(
    world: &mut World,
    actors: &BTreeMap<u32, Entity>,
    actor: u32,
    target: u32,
    target_pos_m: [f32; 3],
    spell_row: u16,
    now: u64,
) {
    let Some(&actor_ent) = actors.get(&actor) else {
        return;
    };
    let can_throw = world.get::<Fighting>(actor_ent).is_some_and(|f| {
        f.0.alive() && !(f.0.force.stunned(now) || f.0.saber.floored() || f.0.grapple.is_some())
    });
    if !can_throw {
        return;
    }
    let target_id = if target == NO_ID { actor } else { target };
    let book = Arc::clone(&world.resource::<RuleBookRes>().0);
    spawn_classic_grenade(
        world,
        actors,
        actor,
        actor_ent,
        target_id,
        target_pos_m,
        spell_row,
        now,
        &book,
    );
}

fn exec_use_consumable(
    world: &mut World,
    actors: &BTreeMap<u32, Entity>,
    c: sim_core::hooks::SimCmdUseConsumable,
) {
    let Some(&actor_ent) = actors.get(&c.actor) else {
        return;
    };
    if !world
        .get::<Fighting>(actor_ent)
        .is_some_and(|f| f.0.alive())
    {
        return;
    }
    let free = c.flags & consumable_flags::FREE_ACTION != 0;
    let Some(spell_row) = deduct_consumable_item(world, c.actor, c.item_id, free, c.spell_row)
    else {
        return;
    };
    if spell_row != 0 {
        let now = world.resource::<Clock>().time_ms;
        let tick = world.resource::<Clock>().tick;
        let target_id = if c.target == NO_ID { c.actor } else { c.target };
        let at = actors
            .get(&target_id)
            .and_then(|&e| world.get::<Player>(e))
            .map_or([0.0; 3], |p| math::scale(p.0.origin, UNIT));
        let is_grenade = crate::combat::grenades::is_grenade(spell_row);
        face_consumable_target(world, actors, c.actor, actor_ent, target_id);
        if is_grenade {
            if let Some(mut f) = world.entity_mut(actor_ent).get_mut::<Fighting>() {
                f.0.combat_until = f.0.combat_until.max(now + crate::combat::COMBAT_MS);
            }
            let book = Arc::clone(&world.resource::<RuleBookRes>().0);
            spawn_classic_grenade(
                world, actors, c.actor, actor_ent, target_id, at, spell_row, now, &book,
            );
        } else {
            // Record `pack.last` so client audio (`power_fx`) plays KOTOR's
            // medpac/stim (`gui_inject`), repair kit (`gui_upgrade`), and
            // shield (`gen_shield*on`) sounds for Classic consumable uses.
            if let Some(mut f) = world.entity_mut(actor_ent).get_mut::<Fighting>() {
                let stamp = if f.0.pack.last.0 == spell_row && f.0.pack.last.1 >= now {
                    f.0.pack.last.1.saturating_add(1)
                } else {
                    now.max(1)
                };
                f.0.pack.last = (spell_row, stamp);
            }
            world.resource_mut::<super::scripts::Casts>().0.push(Cast {
                caster: ObjectId(c.actor),
                row: spell_row,
                target: ObjectId(target_id),
                at,
                caught: vec![ObjectId(target_id)],
                rolled: Vec::new(),
                from_item: true,
                area_effect: None,
            });
        }
        push_consumable_exchange(
            world,
            actors,
            c.actor,
            actor_ent,
            c.target,
            target_id,
            spell_row,
            is_grenade,
            HALF_ROUND_MS,
            now,
            tick,
        );
    }
}

fn exec_set_nav_goal(
    world: &mut World,
    actors: &BTreeMap<u32, Entity>,
    mod_index: u32,
    c: sim_core::hooks::SimCmdSetNavGoal,
) {
    let Some(&actor_ent) = actors.get(&c.actor) else {
        return;
    };
    if !world
        .get::<Fighting>(actor_ent)
        .is_some_and(|f| f.0.alive())
    {
        return;
    }
    let mut is_door_object = false;
    let mut is_object_target = false;
    let point = if c.flags & nav_flags::USE_TARGET_ENTITY != 0 && c.target != NO_ID {
        if let Some(&tgt_ent) = actors.get(&c.target) {
            if let Some(p) = world.get::<Player>(tgt_ent) {
                p.0.origin
            } else if let Some(facts) = world.get::<Object>(tgt_ent).and_then(|o| o.facts.clone()) {
                is_object_target = true;
                is_door_object = facts.kind == crate::module::ObjectKind::Door;
                let att_pos_m = world
                    .get::<Player>(actor_ent)
                    .map_or([0.0; 3], |p| math::scale(p.0.origin, UNIT));
                let goal_m = facts.nearest_use_point(att_pos_m).unwrap_or(facts.position);
                math::scale(goal_m, 1.0 / UNIT)
            } else {
                return;
            }
        } else {
            return;
        }
    } else {
        if !c.point_m.iter().all(|v| v.is_finite()) {
            return;
        }
        math::scale(c.point_m, 1.0 / UNIT)
    };
    let mut range_m = if c.range_m.is_finite() {
        c.range_m.clamp(0.1, 100.0)
    } else {
        1.5
    };
    // For melee approaches to a door's walkable action point, stop near the
    // action point rather than a full melee reach away from it.
    if is_door_object && range_m <= 2.5 {
        range_m = range_m.min(0.8);
    }
    let range = range_m / UNIT;
    let run = c.flags & nav_flags::RUN != 0;
    let target =
        (c.flags & nav_flags::USE_TARGET_ENTITY != 0 && c.target != NO_ID && !is_object_target)
            .then_some(SimId(c.target));
    let face_target = c.flags & nav_flags::FACE_TARGET != 0 || is_object_target;
    let owner_mod = mod_index.min(u32::from(u16::MAX)) as u16;
    world.resource_mut::<ModFacingGoals>().0.remove(&c.actor);
    world.resource_mut::<ModNavGoals>().0.insert(
        c.actor,
        super::ground_nav::NavGoalEntry {
            goal: Goal { point, range, run },
            target,
            face_target,
            owner_mod,
        },
    );
}

fn exec_advance_script_action(world: &mut World, c: sim_core::hooks::SimCmdAdvanceScriptAction) {
    let mut scripts = world.resource_mut::<super::scripts::Scripts>();
    let dropped_intent = match c.status {
        advance_status::CLEAR_ALL => {
            scripts.state.actions.remove(&c.actor);
            scripts.state.goals.remove(&c.actor);
            scripts.state.intents.remove(&c.actor).is_some()
        }
        advance_status::COMPLETED | advance_status::FAILED => {
            let empty = if let Some(queue) = scripts.state.actions.get_mut(&c.actor) {
                if !queue.is_empty() {
                    queue.remove(0);
                }
                queue.is_empty()
            } else {
                false
            };
            if empty {
                scripts.state.actions.remove(&c.actor);
            }
            scripts.state.goals.remove(&c.actor);
            scripts.state.intents.remove(&c.actor).is_some()
        }
        _ => false,
    };
    if dropped_intent {
        // `combat.fire` reads the passive intents from this view later in
        // the same tick, after the view was refreshed in `InputSceneHold`.
        world
            .resource_mut::<sim_world::SceneStrikes>()
            .passive_intents
            .remove(&SimId(c.actor));
    }
}

fn exec_fire_script_event(
    world: &mut World,
    actors: &BTreeMap<u32, Entity>,
    c: sim_core::hooks::SimCmdFireScriptEvent,
) {
    let Some(&actor_ent) = actors.get(&c.actor) else {
        return;
    };
    let hook = match c.event_kind {
        script_event_kind::END_ROUND => ScriptHook::EndRound,
        script_event_kind::PHYSICAL_ATTACKED => ScriptHook::Attacked,
        script_event_kind::HEARTBEAT => ScriptHook::Heartbeat,
        script_event_kind::USER_DEFINED => ScriptHook::UserDefined,
        script_event_kind::DAMAGED => ScriptHook::Damaged,
        script_event_kind::SPELL_CAST_AT => ScriptHook::SpellCastAt,
        script_event_kind::PERCEIVE => ScriptHook::Notice,
        _ => return,
    };
    let script_name = world
        .get::<Object>(actor_ent)
        .and_then(|o| o.facts.as_deref())
        .and_then(|facts| hook.of(facts))
        .map(str::to_string);
    let Some(script_name) = script_name else {
        return;
    };
    // The other object must be one the world has. An attack event with
    // none falls back on the attacker the game last recorded.
    let other = actors
        .contains_key(&c.other)
        .then_some(c.other)
        .or_else(|| {
            (hook == ScriptHook::Attacked)
                .then(|| world.get::<Fighting>(actor_ent)?.0.last_attacker)
                .flatten()
                .map(|(by, _)| by.0)
        });
    let mut pending = Pending::new(&script_name, ObjectId(c.actor));
    match hook {
        ScriptHook::UserDefined => {
            pending.number = c.user_event_number;
            pending.ai = c.user_event_number == 1003;
        }
        ScriptHook::Notice => {
            let Some(other) = other else {
                return;
            };
            if !(1..=4).contains(&c.perception) {
                return;
            }
            pending.entering = Some(ObjectId(other));
            pending.perception = c.perception;
        }
        _ => {}
    }
    let now = world.resource::<Clock>().time_ms;
    let round_ms = world.resource::<RuleBookRes>().0.combat.timing.round_ms;
    let mut scripts = world.resource_mut::<super::scripts::Scripts>();
    let state = &mut scripts.state;
    let mut remember = |key: u8, value: u32| {
        state.last.insert((c.actor, key), value);
    };
    match (hook, other) {
        (ScriptHook::Attacked, Some(by)) => remember(last::ATTACKER, by),
        (ScriptHook::Damaged, Some(by)) => remember(last::DAMAGER, by),
        (ScriptHook::SpellCastAt, Some(by)) => {
            let harmful = c.flags & script_event_flags::HARMFUL != 0;
            remember(last::SPELL_CASTER, by);
            remember(last::SPELL, u32::from(c.spell_row));
            remember(last::SPELL_HARMFUL, u32::from(harmful));
            if harmful {
                remember(last::HOSTILE, by);
            }
        }
        _ => {}
    }
    // The mod's round end stands for the game's: the actor's own round
    // timer starts over, so that the game raises no second end of round
    // for it before a whole round has passed.
    if hook == ScriptHook::EndRound {
        state.rounds.insert(c.actor, now + round_ms);
    }
    state.pending.push(pending);
}

fn exec_set_fighter_target(
    world: &mut World,
    actors: &BTreeMap<u32, Entity>,
    c: sim_core::hooks::SimCmdSetFighterTarget,
) {
    let Some(&actor_ent) = actors.get(&c.actor) else {
        return;
    };
    let target = if c.target == NO_ID {
        None
    } else if actors.contains_key(&c.target) {
        Some(SimId(c.target))
    } else {
        return;
    };
    if let Some(mut f) = world.entity_mut(actor_ent).get_mut::<Fighting>() {
        f.0.target = target;
    }
}

fn exec_lay_mine(
    world: &mut World,
    actors: &BTreeMap<u32, Entity>,
    c: sim_core::hooks::SimCmdLayMine,
    now: u64,
) {
    let Some(&actor_ent) = actors.get(&c.actor) else {
        return;
    };
    let Some(fighter) = world.get::<Fighting>(actor_ent).map(|f| f.0) else {
        return;
    };
    if !fighter.alive() {
        return;
    }
    let Some(pos_units) = world.get::<Player>(actor_ent).map(|p| p.0.origin) else {
        return;
    };
    let level = world.resource::<Static>().0.clone();
    let (Some(library), Some(module)) = (level.scripts(), level.module()) else {
        return;
    };
    let book = Arc::clone(&world.resource::<RuleBookRes>().0);
    let tick = world.resource::<Clock>().tick;
    let in_combat = fighter.combat_until > now || world.resource::<super::InCombat>().0;

    let worn = super::sheet_of(
        world.get::<PlayerSheet>(actor_ent),
        world.get::<Object>(actor_ent),
    );
    let effective = crate::combat::effects::sheet_now_with_rules(worn, &fighter, now, &book);
    let actor_in_party = {
        let scripts = world.resource::<super::scripts::Scripts>();
        let avatar = world.get::<Avatar>(actor_ent).is_some();
        let object = world.get::<Object>(actor_ent);
        avatar
            || scripts
                .state
                .party
                .creatures()
                .any(|member| member == c.actor)
            || object.is_some_and(|o| {
                o.facts
                    .as_deref()
                    .is_some_and(|f| f.faction == crate::combat::sheet::factions::PLAYER)
            })
    };

    // Determine controlling seat for check/refusal notices.
    let tell_seat = world
        .get::<Avatar>(actor_ent)
        .map(|a| a.0)
        .or(fighter.mind.driver)
        .or_else(|| {
            let scripts = world.resource::<super::scripts::Scripts>();
            (super::lent(&scripts.state.party) == Some(SimId(c.actor)))
                .then_some(super::LEADER_SEAT)
        })
        .unwrap_or(super::LEADER_SEAT);

    // Check restrict mode, trap kit ownership, Demolitions skill, and standing mine cap.
    let (row, trap_row, total) = {
        let scripts = world.resource::<super::scripts::Scripts>();
        if scripts.state.party.restrict {
            return;
        }
        let Some(kit) = scripts.state.items.get(&c.item_id) else {
            return;
        };
        let held_ok = kit.slot.is_none()
            && (kit.holder == c.actor || (actor_in_party && kit.holder == crate::inventory::PARTY));
        if !held_ok || kit.stack == 0 {
            return;
        }
        let Some(row) = scripts
            .state
            .item_facts(library.items(), &kit.template)
            .and_then(|facts| facts.trap)
        else {
            return;
        };
        let Some(trap_row) = module.traps.get(usize::from(row)).cloned() else {
            return;
        };
        let Some(total) = crate::stealth::total(
            Some(library),
            &worn,
            &effective,
            crate::combat::sheet::skills::DEMOLITIONS,
        ) else {
            world.resource_mut::<crate::notice::Notices>().0.push((
                tell_seat,
                crate::notice::Notice::Line(super::locks::lines::CANNOT_USE_SKILL),
            ));
            return;
        };
        let standing_laid = scripts
            .state
            .traps
            .iter()
            .filter(|(id, kept)| {
                kept.laid.is_some()
                    && actors.contains_key(*id)
                    && kept.creator.is_some_and(|creator| {
                        creator == c.actor || scripts.state.party.creatures().any(|m| m == creator)
                    })
            })
            .count();
        if standing_laid >= book.traps.lay.most {
            world.resource_mut::<crate::notice::Notices>().0.push((
                tell_seat,
                crate::notice::Notice::Line(super::locks::lines::CANNOT_USE_SKILL),
            ));
            return;
        }
        (row, trap_row, total)
    };

    let mut rng = crate::rng::SimRng::new(tick, u64::from(c.actor) ^ 0x4D49_4E45);
    let roll = in_combat.then(|| 1 + rng.below(book.interaction.checks.die) as u8);
    let ranks = worn.skills[crate::combat::sheet::skills::DEMOLITIONS];
    let (got, laid) = crate::traps::lay_with_rules(total, ranks, roll, &trap_row, &book);
    world.resource_mut::<crate::notice::Notices>().0.push((
        tell_seat,
        crate::notice::Notice::Check {
            skill: super::locks::lines::SET_MINE,
            roll,
            total: got - i16::from(roll.unwrap_or(book.interaction.checks.taken)),
            dc: trap_row.set_dc,
            success: got >= i16::from(trap_row.set_dc),
        },
    ));
    let Some(laid) = laid else {
        return;
    };

    let pos_m = math::scale(pos_units, UNIT);
    let point_valid = c.point_m.iter().all(|v| v.is_finite());
    let feet = if c.flags & sim_core::hooks::lay_mine_flags::AT_POINT != 0 && point_valid {
        c.point_m
    } else {
        let base = if point_valid && c.point_m != [0.0; 3] {
            c.point_m
        } else {
            pos_m
        };
        [base[0], base[1], base[2] + crate::motion::SOLE_Z * UNIT]
    };

    let Some(template) = level.template(
        crate::module::ObjectKind::Trigger,
        &crate::traps::laid_template(row),
    ) else {
        return;
    };
    let mut facts = (*template).clone();
    facts.position = feet;

    // Collect party member IDs so the laid mine is immediately detected by the party.
    let party_ids: Vec<u32> = {
        let party_creatures: Vec<u32> = world
            .resource::<super::scripts::Scripts>()
            .state
            .party
            .creatures()
            .collect();
        let mut ids: Vec<u32> = world
            .query::<(&Id, Option<&Avatar>)>()
            .iter(world)
            .filter_map(|(id, avatar)| {
                let in_party = avatar.is_some() || party_creatures.contains(&id.0.0);
                in_party.then_some(id.0.0)
            })
            .collect();
        if !ids.contains(&c.actor) {
            ids.push(c.actor);
        }
        ids.sort_unstable();
        ids.dedup();
        ids
    };

    let mine_id = {
        let mut next = world.resource_mut::<super::NextId>();
        let id = next.0;
        next.0 += 1;
        id
    };
    let index = world.resource_mut::<super::Module>().instances.make(
        &level,
        crate::snapshot::Spawned {
            kind: crate::module::ObjectKind::Trigger,
            template: facts.template.clone(),
            yaw: 0.0,
            holds: Vec::new(),
        },
    );
    {
        let mut scripts = world.resource_mut::<super::scripts::Scripts>();
        scripts.state.use_one(c.item_id);
        scripts.invalidate_goods();
        scripts.state.traps.insert(
            mine_id,
            crate::script::TrapState {
                detected_by: party_ids,
                creator: Some(c.actor),
                faction: Some(effective.faction),
                laid: Some(laid),
                disabled: false,
                owner_demolitions: total.clamp(-128, 127) as i8,
            },
        );
    }
    world.spawn((
        Id(SimId(mine_id)),
        Object {
            kind: crate::module::ObjectKind::Trigger,
            index,
            state: crate::snapshot::ObjectState {
                state: facts.state,
                trap: crate::snapshot::trap::PARTY_SEES,
                ..crate::snapshot::ObjectState::default()
            },
            facts: Some(Arc::new(facts)),
        },
        super::Placed(feet),
    ));
    if let Some(mut fighting) = world.entity_mut(actor_ent).get_mut::<Fighting>() {
        fighting.0.acting = Some(crate::combat::idle::Acting {
            animation: crate::traps::animations::SET,
            since: now,
            ms: book.traps.lay.ms.min(u64::from(u32::MAX)) as u32,
            origin: crate::combat::idle::ActingOrigin::Skill,
        });
    }
}

/// Returns the active `[sim]` mod index replacing `items.combat`, if any.
pub(super) fn items_combat_provider(
    hooks: &Hooks,
    modes: &super::modes::ActiveSimModes,
) -> Option<u16> {
    hooks
        .sim_modes
        .iter()
        .find(|spec| {
            spec.caps.contains(crate::hooks::ModeCaps::ITEMS_COMBAT) && modes.is_spec_active(spec)
        })
        .map(|spec| spec.mod_index)
}

/// Returns the consumable category (`consumable_kind`) for a non-plot,
/// non-mine combat consumable item, or `None` when the engine should handle
/// the item use directly.
fn combat_use_item_kind(
    level: &super::Level,
    scripts_state: &crate::script::State,
    item: u32,
) -> Option<u8> {
    let library = level.scripts()?;
    let held = scripts_state.items.get(&item)?;
    let facts = scripts_state.item_facts(library.items(), &held.template)?;
    if facts.plot {
        return None;
    }
    let (kind, _) = classify_item_consumable(facts)?;
    (kind != consumable_kind::MINE).then_some(kind)
}

fn exec_switch_weapon_set(
    world: &mut World,
    actors: &BTreeMap<u32, Entity>,
    c: sim_core::hooks::SimCmdSwitchWeaponSet,
    now: u64,
) {
    // K1 has only one weapon set: while the game is K1 and `rules.kotor` is
    // replaced, refuse every weapon-set swap (Phase E, Part 4.6).
    let level = world.resource::<Static>().0.clone();
    if level.game() == Game::K1
        && world
            .resource::<super::modes::ActiveSimModes>()
            .replaced(crate::hooks::ModeCaps::RULES_KOTOR)
    {
        return;
    }
    let Some(&actor_ent) = actors.get(&c.actor) else {
        return;
    };
    let Some(f) = world.get::<Fighting>(actor_ent) else {
        return;
    };
    if !f.0.alive() || f.0.grapple.is_some() {
        return;
    }
    let in_combat = f.0.combat_until > now;
    if let Some(library) = level.scripts() {
        let catalog = library.items();
        let worn = super::sheet_of(
            world.get::<PlayerSheet>(actor_ent),
            world.get::<Object>(actor_ent),
        );
        let updated = {
            let mut scripts = world.resource_mut::<super::scripts::Scripts>();
            let mut out = crate::script::Out::default();
            let _ = scripts.state.switch_weapons(&mut out, c.actor);
            scripts.invalidate_goods();
            out.worn_before
                .into_iter()
                .find(|(who, _)| *who == c.actor)
                .map(|(who, before)| {
                    let after = scripts.state.worn(who);
                    scripts.state.redress(catalog, worn, &before, &after)
                })
        };
        if let Some(sheet) = updated {
            world.entity_mut(actor_ent).insert(PlayerSheet(sheet));
        }
    } else {
        // Box/arena fallback: toggle active weapon set flag and swap hand slots.
        {
            let mut sets = world.resource_mut::<ModWeaponSets>();
            let cur = sets.0.entry(c.actor).or_insert(0);
            *cur = u8::from(*cur == 0);
        }
        if let Some(mut ps) = world.entity_mut(actor_ent).get_mut::<PlayerSheet>() {
            ps.0.weapons.swap(0, 1);
        }
    }
    if in_combat {
        if let Some(mut f) = world.entity_mut(actor_ent).get_mut::<Fighting>() {
            f.0.weapon_wait_ms = f.0.weapon_wait_ms.max(0) + crate::combat::SWAP_MS;
        }
        ready_weapon_for_combat(world, actor_ent);
    }
}

fn exec_apply_temp_round_mod(
    world: &mut World,
    actors: &BTreeMap<u32, Entity>,
    mod_index: u32,
    c: sim_core::hooks::SimCmdApplyTempRoundMod,
    now: u64,
) {
    let Some(&actor_ent) = actors.get(&c.actor) else {
        return;
    };
    if !world
        .get::<Fighting>(actor_ent)
        .is_some_and(|f| f.0.alive())
    {
        return;
    }
    let until = if c.flags & temp_mod_flags::DURATION_MS != 0 {
        if c.expires_ms == 0 {
            return;
        }
        now.saturating_add(c.expires_ms.min(MAX_TEMP_MOD_DURATION_MS))
    } else {
        if c.expires_ms <= now {
            return;
        }
        c.expires_ms
            .min(now.saturating_add(MAX_TEMP_MOD_DURATION_MS))
    };
    // What each nonzero delta changes, of what (all three saves for a
    // save), and by at most how much.
    let changes: Vec<(Modifies, u8, i16)> = [
        (Modifies::Defence, 0, c.ac_delta, MAX_TEMP_MOD_DELTA),
        (Modifies::Attack, 0, c.attack_delta, MAX_TEMP_MOD_DELTA),
        (Modifies::Save, ALL_SAVES, c.save_delta, MAX_TEMP_MOD_DELTA),
        (Modifies::Damage, 0, c.damage_delta, MAX_TEMP_MOD_DELTA),
        (
            Modifies::Attacks,
            0,
            c.attacks_delta,
            MAX_TEMP_ATTACKS_DELTA,
        ),
    ]
    .into_iter()
    .filter(|&(_, _, delta, _)| delta != 0)
    .map(|(modifies, of, delta, most)| (modifies, of, delta.clamp(-most, most)))
    .collect();
    let first_id = {
        let mut scripts = world.resource_mut::<super::scripts::Scripts>();
        let id = scripts.state.next_effect;
        scripts.state.next_effect = id.wrapping_add(changes.len() as u32);
        id
    };
    let Some(mut fighting) = world.get_mut::<Fighting>(actor_ent) else {
        return;
    };
    let f = &mut fighting.0;
    for (n, (modifies, of, amount)) in changes.into_iter().enumerate() {
        let lasting = Lasting {
            modifies,
            amount,
            of,
            until,
            spell: MOD_ROUND_SPELL,
            by: c.actor,
            id: first_id.wrapping_add(n as u32),
            at: now,
            third: mod_index,
        };
        effects::add(f, lasting, now);
    }
    match c.shield_delta {
        0 => {}
        drain if drain < 0 => {
            if let Some(shield) = f.pack.shield.as_mut() {
                shield.drain(drain.unsigned_abs());
            }
        }
        more => {
            let points = more.unsigned_abs().min(MAX_TEMP_SHIELD_POINTS);
            match f.pack.shield.as_mut() {
                // A shield a mod gave earlier takes the points on.
                Some(s) if s.row == MOD_ROUND_SPELL && s.until > now => {
                    s.left = s.left.saturating_add(points).min(MAX_TEMP_SHIELD_POINTS);
                    s.until = s.until.max(until);
                }
                // An item's or a Force power's shield that is still up
                // stays as it is.
                Some(s) if s.until > now && !s.spent() => {}
                _ => {
                    f.pack.shield = Some(Shielded::item(MOD_ROUND_SPELL, u16::MAX, points, until));
                }
            }
        }
    }
    if c.flags & (temp_mod_flags::STUN | temp_mod_flags::FEAR) != 0 {
        f.force.stunned_until = f.force.stunned_until.max(until);
        f.force.hold = if c.flags & temp_mod_flags::STUN != 0 {
            Hold::Stun
        } else {
            Hold::Fear
        };
    }
    if c.flags & temp_mod_flags::KNOCKDOWN != 0 {
        f.knock_down(now, until.saturating_sub(now));
    }
}

fn exec_request_pause(
    world: &mut World,
    mod_index: u32,
    c: sim_core::hooks::SimCmdRequestPause,
    notice_sink: &mut ModNoticeSink,
    seat_count: u8,
) {
    // A mod may only ask for an automatic pause, never resume or override one.
    if c.flags & (pause_flags::RESUME | pause_flags::FORCE) != 0 {
        return;
    }
    let seat = super::LEADER_SEAT;
    let did_set = {
        let mut party = world.resource_mut::<super::party::PartyState>();
        let should_set = party.paused_by.is_none();
        // As a player's own pause, a mod's pause leaves the party's ready
        // check for leaving the area as it is.
        if should_set {
            party.paused_by = Some(seat);
        }
        should_set
    };
    if did_set {
        let mut mod_pause = world.resource_mut::<ModPauseState>();
        mod_pause.owner_mod = Some(mod_index);
        mod_pause.reason_tag = Some(c.reason_tag);
        let mut payload = Vec::with_capacity(4);
        payload.extend_from_slice(&c.reason_tag.to_le_bytes());
        payload.push(seat.0);
        payload.push(0);
        notice_sink.push(
            None,
            mod_index.min(u32::from(u16::MAX)) as u16,
            sim_core::hooks::MOD_NOTICE_TAG_PAUSE_REASON,
            payload,
            seat_count,
        );
    }
}

/// Undoes what a `[sim]` mod left in the world when its mode is switched
/// off (`modes::transition`, step 11). Removes ONLY the entries owned by
/// `mod_index`: its walk goals, its facing goals, its temporary round
/// modifiers (`MOD_ROUND_SPELL` effects whose `third` is `mod_index`), its
/// round spell shields, all of its component rows across every entity, and
/// its pause reason. The game stays paused until a player resumes it.
pub(crate) fn cleanup_deactivated_mod(world: &mut World, mod_index: u16) {
    world
        .resource_mut::<ModNavGoals>()
        .0
        .retain(|_, entry| entry.owner_mod != mod_index);
    world
        .resource_mut::<ModFacingGoals>()
        .0
        .retain(|_, entry| entry.owner_mod != mod_index);
    let mine = |l: &Lasting| l.spell == MOD_ROUND_SPELL && l.third == u32::from(mod_index);
    let mut q = world.query::<&mut Fighting>();
    for mut fighting in q.iter_mut(world) {
        let f = &mut fighting.0;
        for slot in &mut f.effects.lasting {
            if slot.as_ref().is_some_and(mine) {
                *slot = None;
            }
        }
        if f.pack.shield.is_some_and(|s| s.row == MOD_ROUND_SPELL) {
            f.pack.shield = None;
        }
    }
    world
        .resource_mut::<crate::components::ModComponentTables>()
        .clear_mod(u32::from(mod_index));
    let mut mod_pause = world.resource_mut::<ModPauseState>();
    if mod_pause.owner_mod == Some(u32::from(mod_index)) {
        mod_pause.owner_mod = None;
        mod_pause.reason_tag = None;
    }
}

enum MergedEntry<'a, H: ?Sized> {
    Hook(sim_core::hooks::HookKey, &'a H),
    Mode(sim_core::hooks::HookKey, &'a mut dyn CombatMode),
}

/// Visits entries from a `HookList` and `CombatModes` together in
/// ascending [`sim_core::hooks::HookKey`] order so mixed profiles preserve the
/// exact dispatch order of a single hook list.
fn for_each_by_key<'a, H: ?Sized + 'a>(
    hooks: impl Iterator<Item = (sim_core::hooks::HookKey, &'a H)>,
    modes: &'a mut [(sim_core::hooks::HookKey, Box<dyn CombatMode>)],
    mut visit: impl FnMut(MergedEntry<'_, H>),
) {
    let mut hooks = hooks.peekable();
    let mut modes = modes.iter_mut().peekable();
    loop {
        match (hooks.peek().map(|(k, _)| *k), modes.peek().map(|(k, _)| *k)) {
            (Some(hk), Some(mk)) if hk <= mk => {
                let (key, hook) = hooks.next().expect("peeked hook");
                visit(MergedEntry::Hook(key, hook));
            }
            (Some(_), None) => {
                let (key, hook) = hooks.next().expect("peeked hook");
                visit(MergedEntry::Hook(key, hook));
            }
            (_, Some(_)) => {
                let (key, mode) = modes.next().expect("peeked mode");
                visit(MergedEntry::Mode(*key, mode.as_mut()));
            }
            (None, None) => break,
        }
    }
}

/// Runs [`CombatMode::on_mode_change`] for each `(mod_index, is_active, is_initial)`
/// transition detected during `Stage::ModModeSwitch`.
pub(crate) fn dispatch_mode_changes(
    world: &mut World,
    transitions: &[(u16, bool, bool)],
    now: u64,
    tick: u64,
    paused: bool,
) {
    if transitions.is_empty() || world.resource::<CombatModes>().is_empty() {
        return;
    }
    let actors = ActorSnap::from_world(world, now);
    let objects = ObjectTargetSnap::from_world(world);
    let door_states = collect_door_states(world);
    let level = world.resource::<Static>().0.clone();
    let book = Arc::clone(&world.resource::<RuleBookRes>().0);
    let game_byte = match level.game() {
        Game::K1 => 0,
        Game::Tsl => 1,
    };

    let mut components = world
        .remove_resource::<crate::components::ModComponentTables>()
        .expect("ModComponentTables resource missing");
    let mut mod_kv = world
        .remove_resource::<crate::kv::ModKvStore>()
        .expect("ModKvStore resource missing");
    let mut combat_modes = world
        .remove_resource::<CombatModes>()
        .expect("CombatModes resource missing");
    let cmds = {
        let hooks = world.resource::<Hooks>();
        let scripts = world.resource::<super::scripts::Scripts>();
        let settings = world.resource::<ModSettings>();
        let weapon_sets = world.resource::<ModWeaponSets>();
        let mut host = WorldSimV7Host::new(
            now,
            paused,
            &actors,
            &objects,
            door_states.as_deref(),
            &level,
            &book,
            &scripts.state,
            &hooks.mod_ids,
            settings,
            weapon_sets,
            &mut components,
            &mut mod_kv,
        );
        for &(mod_index, is_active, is_initial) in transitions {
            let mut flags = 0u32;
            if is_initial {
                flags |= mode_change_flags::INITIAL;
            }
            if paused {
                flags |= mode_change_flags::PAUSED;
            }
            let ctx = ModeChangeCtx {
                now_ms: now,
                tick,
                mod_index,
                is_active: u8::from(is_active),
                game: game_byte,
                flags,
            };
            combat_modes.for_each_mode_change_mut(|key, mode| {
                if key.mod_index == u32::from(mod_index) {
                    let mut combat_world = WorldCombatWorld::new(&mut host, key.mod_index);
                    mode.on_mode_change(&ctx, is_active, &mut combat_world);
                }
            });
        }
        host.take_cmds()
    };
    world.insert_resource(combat_modes);
    world.insert_resource(components);
    world.insert_resource(mod_kv);
    apply_sim_cmds(world, cmds, now, paused);
}

/// Runs live (unpaused) `Action::Mod` hooks and active `kjk_combat_tick` hooks
/// during `Stage::ModCombat`.
/// Whether a seat opened, unlocked or bashed a door in this step's input
/// (`combat_ctx_flags::DOOR_USED`).
fn door_used(world: &mut World) -> bool {
    let doors: Vec<u32> = (world.resource::<super::Inputs>().0.actions().iter())
        .filter_map(|(_, action)| match *action {
            crate::action::Action::Use {
                object,
                verb: crate::action::Verb::Open,
            }
            | crate::action::Action::Unlock { object, .. }
            | crate::action::Action::Bash(object) => Some(object),
            _ => None,
        })
        .collect();
    let battered_ids: Vec<SimId> = world
        .resource::<super::objects::Battered>()
        .0
        .iter()
        .map(|b| b.object)
        .collect();
    if doors.is_empty() && battered_ids.is_empty() {
        return false;
    }
    let mut objects = world.query::<(&Id, &super::Object)>();
    objects.iter(world).any(|(id, object)| {
        object.kind == crate::module::ObjectKind::Door
            && (doors.contains(&object.index) || battered_ids.contains(&id.0))
    })
}

pub(crate) fn run_mod_combat_stage(world: &mut World) {
    let clock = world.resource::<Clock>();
    let now = clock.time_ms;
    let tick = clock.tick;
    let dt_ms = clock.msec;

    let has_action_handlers =
        !world.resource::<Hooks>().action.is_empty() || !world.resource::<CombatModes>().is_empty();
    let has_mod_actions = has_action_handlers && {
        let items_provider = items_combat_provider(
            world.resource::<Hooks>(),
            world.resource::<super::modes::ActiveSimModes>(),
        );
        world.resource::<Inputs>().0.actions().iter().any(|(_, a)| {
            matches!(a, Action::Mod { .. })
                || (items_provider.is_some() && matches!(a, Action::UseItem { .. }))
        })
    };

    let scene_held = world.resource::<super::scene::Held>().world;
    let in_minigame = world.resource::<super::minigame::Minigame>().0.is_some();
    if !scene_held && !in_minigame {
        tick_pending_classic_casts(world, now);
    }
    let active_combat_mods: Vec<u16> = if scene_held || in_minigame {
        Vec::new()
    } else {
        let hooks = world.resource::<Hooks>();
        let combat_modes = world.resource::<CombatModes>();
        let modes = world.resource::<super::modes::ActiveSimModes>();
        if combat_modes.is_empty() {
            Vec::new()
        } else {
            hooks
                .sim_modes
                .iter()
                .filter(|spec| spec.combat_action() && modes.is_spec_active(spec))
                .map(|spec| spec.mod_index)
                .collect()
        }
    };

    if !has_mod_actions && active_combat_mods.is_empty() {
        return;
    }

    let actors = ActorSnap::from_world(world, now);
    let objects = ObjectTargetSnap::from_world(world);
    let door_states = collect_door_states(world);
    let level = world.resource::<Static>().0.clone();
    let book = Arc::clone(&world.resource::<RuleBookRes>().0);

    // 1. Live (non-paused) `Action::Mod` dispatch with full ABI v7 `SimV7Host`,
    //    plus combat `Action::UseItem` forwarded to the active mode replacing
    //    `items.combat`.
    if has_mod_actions {
        let items_provider = items_combat_provider(
            world.resource::<Hooks>(),
            world.resource::<super::modes::ActiveSimModes>(),
        );
        let actions: Vec<(Seat, Action)> = {
            let scripts = world.resource::<super::scripts::Scripts>();
            world
                .resource::<Inputs>()
                .0
                .actions()
                .iter()
                .filter(|(_, a)| match a {
                    Action::Mod { .. } => true,
                    Action::UseItem { item, .. } => {
                        items_provider.is_some()
                            && combat_use_item_kind(&level, &scripts.state, *item).is_some()
                    }
                    _ => false,
                })
                .cloned()
                .collect()
        };
        if !actions.is_empty() {
            let extras: BTreeMap<Seat, u64> = actions
                .iter()
                .map(|(seat, _)| {
                    let extra = world
                        .resource::<Inputs>()
                        .0
                        .get(*seat)
                        .map_or(0, |cmd| cmd.extra);
                    (*seat, extra)
                })
                .collect();
            run_mod_actions_with_v7(
                world,
                &actions,
                &extras,
                &actors,
                &objects,
                door_states.as_deref(),
                now,
                false,
            );
        }
    }

    if active_combat_mods.is_empty() {
        return;
    }

    // Re-snapshot actors only if `Action::Mod` ran and could have mutated state.
    let (actors, objects) = if has_mod_actions {
        (
            ActorSnap::from_world(world, now),
            ObjectTargetSnap::from_world(world),
        )
    } else {
        (actors, objects)
    };
    // In co-op, only the characters at a Pazaak table stop; every other player
    // keeps fighting in Classic rounds. Skip the tick only when every controlled
    // seat is at a table (including single-player Pazaak).
    let pazaak_busy: Vec<u32> = {
        let tabled = &world.resource::<super::Tabled>().0;
        let mut busy = Vec::new();
        if !tabled.is_empty() {
            let lent = super::lent(&world.resource::<super::scripts::Scripts>().state.party);
            let avatars = actors.values().map(|a| (a.id, a.avatar));
            let mut seat_bodies: Vec<(Seat, u32)> = Vec::new();
            for snap in actors.values() {
                if let Some(seat) = super::scripts::seats::seat_of(snap.id, avatars.clone(), lent) {
                    seat_bodies.push((seat, snap.id.0));
                }
            }
            seat_bodies.sort_by_key(|&(seat, _)| seat);
            for table in tabled {
                if !busy.contains(&table.player) {
                    busy.push(table.player);
                }
                for &watcher in &table.watchers {
                    if !busy.contains(&watcher) {
                        busy.push(watcher);
                    }
                }
            }
            for &(seat, body) in &seat_bodies {
                if crate::pazaak::played_by(tabled, seat, seat_bodies.iter().copied()).is_some()
                    && !busy.contains(&body)
                {
                    busy.push(body);
                }
            }
            if !seat_bodies.is_empty() && seat_bodies.iter().all(|&(_, body)| busy.contains(&body))
            {
                return;
            }
        }
        busy
    };

    let in_combat = world.resource::<super::InCombat>().0;
    let party_solo = world.resource::<super::scripts::Scripts>().state.party.solo;
    let game_byte = match level.game() {
        Game::K1 => 0,
        Game::Tsl => 1,
    };
    let taken = world.resource::<super::DamageTaken>().0;
    let difficulty = if taken.party() <= 75 {
        0
    } else if taken.party() >= 150 {
        2
    } else {
        1
    };
    let friendly_fire = match level.friendly_fire() {
        FriendlyFire::Off => 0,
        FriendlyFire::Area => 1,
        FriendlyFire::Full => 2,
    };
    let mut ctx_flags = 0u32;
    if in_combat {
        ctx_flags |= combat_ctx_flags::IN_COMBAT;
    }
    if party_solo {
        ctx_flags |= combat_ctx_flags::SOLO;
    }
    if door_used(world) {
        ctx_flags |= combat_ctx_flags::DOOR_USED;
    }
    let conversations = world.resource::<super::scene::Held>().world_conversations;
    let ctx = CombatStepCtx {
        now_ms: now,
        tick,
        dt_ms,
        flags: ctx_flags,
        active_count: actors.len().min(usize::from(u16::MAX)) as u16,
        game: game_byte,
        difficulty,
        friendly_fire,
        party_damage_pct: taken.party(),
        enemy_damage_pct: taken.enemies(),
        conversations,
        ..CombatStepCtx::default()
    };

    let mut components = world
        .remove_resource::<crate::components::ModComponentTables>()
        .expect("ModComponentTables resource missing");
    let mut mod_kv = world
        .remove_resource::<crate::kv::ModKvStore>()
        .expect("ModKvStore resource missing");
    let mut combat_modes = world
        .remove_resource::<CombatModes>()
        .expect("CombatModes resource missing");
    let cmds = {
        let hooks = world.resource::<Hooks>();
        let scripts = world.resource::<super::scripts::Scripts>();
        let settings = world.resource::<ModSettings>();
        let weapon_sets = world.resource::<ModWeaponSets>();
        let mut host = WorldSimV7Host::new(
            now,
            false,
            &actors,
            &objects,
            door_states.as_deref(),
            &level,
            &book,
            &scripts.state,
            &hooks.mod_ids,
            settings,
            weapon_sets,
            &mut components,
            &mut mod_kv,
        )
        .with_pazaak_busy(pazaak_busy);
        for (key, mode) in combat_modes.entries_mut() {
            if active_combat_mods
                .iter()
                .any(|&idx| u32::from(idx) == key.mod_index)
            {
                let mut combat_world = WorldCombatWorld::new(&mut host, key.mod_index);
                mode.tick(&ctx, &mut combat_world);
            }
        }
        host.take_cmds()
    };
    world.insert_resource(combat_modes);
    world.insert_resource(components);
    world.insert_resource(mod_kv);
    apply_sim_cmds(world, cmds, now, false);
}

/// Runs `Action::Mod` hooks and native combat mode actions during a zero-dt
/// paused step (`Stage::ModPausedActions`) with `paused = true`, enforcing
/// `pause_safe()`.
pub(crate) fn run_paused_mod_actions(world: &mut World, actions: &[(Seat, Action)], now: u64) {
    let has_matching = {
        let hooks = world.resource::<Hooks>();
        let has_handlers = !hooks.action.is_empty() || !world.resource::<CombatModes>().is_empty();
        if !has_handlers {
            false
        } else {
            let items_provider =
                items_combat_provider(hooks, world.resource::<super::modes::ActiveSimModes>());
            let level = &world.resource::<Static>().0;
            let scripts = world.resource::<super::scripts::Scripts>();
            actions.iter().any(|(_, a)| match a {
                Action::Mod { mod_index, tag, .. } => {
                    !hooks.pause_actions.is_empty() && hooks.action_passes_break(*mod_index, *tag)
                }
                Action::UseItem { item, .. } => {
                    items_provider.is_some()
                        && combat_use_item_kind(level, &scripts.state, *item).is_some()
                }
                _ => false,
            })
        }
    };
    if !has_matching {
        return;
    }
    let actors = ActorSnap::from_world(world, now);
    let objects = ObjectTargetSnap::from_world(world);
    let door_states = collect_door_states(world);
    let extras: BTreeMap<Seat, u64> = actions
        .iter()
        .map(|(seat, _)| {
            let extra = world
                .resource::<Inputs>()
                .0
                .get(*seat)
                .map_or(0, |cmd| cmd.extra);
            (*seat, extra)
        })
        .collect();
    run_mod_actions_with_v7(
        world,
        actions,
        &extras,
        &actors,
        &objects,
        door_states.as_deref(),
        now,
        true,
    );
}

#[allow(clippy::too_many_arguments)]
fn run_mod_actions_with_v7(
    world: &mut World,
    actions: &[(Seat, Action)],
    extras: &BTreeMap<Seat, u64>,
    actors: &BTreeMap<u32, ActorSnap>,
    objects: &BTreeMap<u32, ObjectTargetSnap>,
    door_states: Option<&[u8]>,
    now: u64,
    paused: bool,
) {
    let level = world.resource::<Static>().0.clone();
    let book = Arc::clone(&world.resource::<RuleBookRes>().0);
    let lent = super::lent(&world.resource::<super::scripts::Scripts>().state.party);
    let mut components = world
        .remove_resource::<crate::components::ModComponentTables>()
        .expect("ModComponentTables resource missing");
    let mut mod_kv = world
        .remove_resource::<crate::kv::ModKvStore>()
        .expect("ModKvStore resource missing");
    let mut scripts = world
        .remove_resource::<super::scripts::Scripts>()
        .expect("Scripts resource missing");
    let mut combat_modes = world
        .remove_resource::<CombatModes>()
        .expect("CombatModes resource missing");

    let (cmds, pending_applied, pending_removed, pending_next_effect) = {
        let hooks = world.resource::<Hooks>();
        let settings = world.resource::<ModSettings>();
        let weapon_sets = world.resource::<ModWeaponSets>();
        let mut applied_out = Vec::new();
        let mut removed_out = Vec::new();
        let mut next_effect = scripts.state.next_effect;
        let mut host = WorldSimV7Host::new(
            now,
            paused,
            actors,
            objects,
            door_states,
            &level,
            &book,
            &scripts.state,
            &hooks.mod_ids,
            settings,
            weapon_sets,
            &mut components,
            &mut mod_kv,
        );
        let items_provider =
            items_combat_provider(hooks, world.resource::<super::modes::ActiveSimModes>());
        for (seat, action) in actions {
            match action {
                Action::Mod {
                    mod_index,
                    tag,
                    payload,
                } => {
                    if paused && !hooks.action_passes_break(*mod_index, *tag) {
                        continue;
                    }
                    let avatars = actors.values().map(|a| (a.id, a.avatar));
                    let Some(actor) = super::scripts::seats::body_of(*seat, avatars, lent) else {
                        continue;
                    };
                    let target = actors
                        .get(&actor.0)
                        .and_then(|a| a.fighter.target)
                        .map(|t| ObjectId(t.0));
                    let target_id = target.map_or(NO_ID, |id| id.0);
                    let extra = extras.get(seat).copied().unwrap_or(0);
                    let slice =
                        &payload[..payload.len().min(sim_core::hooks::MAX_MOD_ACTION_PAYLOAD)];
                    let ctx = sim_core::hooks::ActionCtx {
                        now_ms: now,
                        inputs: hooks.mod_inputs(u32::from(*mod_index), extra),
                        actor: actor.0,
                        target: target_id,
                        tag: *tag,
                        payload_len: slice.len() as u16,
                        reserved: sim_core::hooks::ActionCtx::encode_caller(
                            seat.0,
                            host.is_paused(),
                        ),
                    };
                    host.caller_seat = Some(*seat);
                    for_each_by_key(hooks.action.keyed(), combat_modes.entries_mut(), |entry| {
                        match entry {
                            MergedEntry::Hook(key, hook)
                                if key.mod_index == u32::from(*mod_index) =>
                            {
                                crate::hooks::run_one_mod_action_v7(
                                    hooks,
                                    key,
                                    hook,
                                    &ctx,
                                    slice,
                                    ObjectId(actor.0),
                                    target_id,
                                    &mut next_effect,
                                    &mut applied_out,
                                    &mut removed_out,
                                    &mut host,
                                    now,
                                );
                            }
                            MergedEntry::Mode(key, mode)
                                if key.mod_index == u32::from(*mod_index) =>
                            {
                                let mut combat_world =
                                    WorldCombatWorld::new(&mut host, key.mod_index);
                                mode.on_action(&ctx, slice, &mut combat_world);
                            }
                            _ => {}
                        }
                    });
                    host.caller_seat = None;
                }
                Action::UseItem { who, item, target } => {
                    let Some(mod_index) = items_provider else {
                        continue;
                    };
                    let Some(kind) = combat_use_item_kind(&level, &scripts.state, *item) else {
                        continue;
                    };
                    let avatars = actors.values().map(|a| (a.id, a.avatar));
                    let Some(actor) = super::scripts::seats::body_of(*seat, avatars, lent) else {
                        continue;
                    };
                    let actor_target = actors
                        .get(&actor.0)
                        .and_then(|a| a.fighter.target)
                        .map_or(NO_ID, |t| t.0);
                    let extra = extras.get(seat).copied().unwrap_or(0);
                    let ctx = sim_core::hooks::ActionCtx {
                        now_ms: now,
                        inputs: hooks.mod_inputs(u32::from(mod_index), extra),
                        actor: actor.0,
                        target: actor_target,
                        tag: 0,
                        payload_len: 0,
                        reserved: sim_core::hooks::ActionCtx::encode_caller(
                            seat.0,
                            host.is_paused(),
                        ),
                    };
                    let request = UseItemRequest {
                        kind,
                        actor: *who,
                        item_id: *item,
                        target: *target,
                    };
                    host.caller_seat = Some(*seat);
                    for (key, mode) in combat_modes.entries_mut() {
                        if key.mod_index == u32::from(mod_index) {
                            let mut combat_world = WorldCombatWorld::new(&mut host, key.mod_index);
                            mode.on_use_item(&ctx, request, &mut combat_world);
                        }
                    }
                    host.caller_seat = None;
                }
                _ => continue,
            }
        }
        (host.take_cmds(), applied_out, removed_out, next_effect)
    };
    scripts.state.next_effect = pending_next_effect;
    let base_applied = scripts.state.applied.len() as u32;
    scripts.state.applied.extend(pending_applied);
    for (who, id, rel_after) in pending_removed {
        scripts
            .state
            .removed
            .push((who, id, base_applied + rel_after));
    }
    world.insert_resource(combat_modes);
    world.insert_resource(scripts);
    world.insert_resource(components);
    world.insert_resource(mod_kv);
    apply_sim_cmds(world, cmds, now, paused);
}

/// Checks if `spec` is active in `modes` (helper exposed for tests and modes).
#[allow(dead_code)]
pub(crate) fn spec_replaces_combat(
    spec: &SimModeSpec,
    modes: &super::modes::ActiveSimModes,
) -> bool {
    spec.combat_action() && modes.is_spec_active(spec)
}
