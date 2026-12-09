//! Sim ABI v7 host runtime: deterministic `"kjk_sim"` query implementation,
//! typed runtime `ModSettings`, validated `SimCmd` executor, and
//! `kjk_combat_tick` / `kjk_on_mode_change` / ABI v7 `kjk_on_action` dispatch
//! (PR 5.2).

use std::collections::BTreeMap;
use std::sync::Arc;

use bevy_ecs::prelude::*;
use collision::UNIT;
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
use crate::module::{ObjectData, ObjectKind, Side};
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
#[derive(Resource, Debug, Clone, Default)]
pub(crate) struct ModNavGoals(pub BTreeMap<u32, super::ground_nav::NavGoalEntry>);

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
}

impl ActorSnap {
    fn from_world(world: &mut World, now: u64) -> BTreeMap<u32, ActorSnap> {
        let book = Arc::clone(&world.resource::<RuleBookRes>().0);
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
                },
            );
        }
        map
    }
}

pub(super) fn collect_door_states(world: &mut World) -> Option<Vec<u8>> {
    let mut states = Vec::new();
    let mut q = world.query::<&Object>();
    for object in q.iter(world) {
        if object.kind == ObjectKind::Door {
            let idx = object.index as usize;
            if idx >= states.len() {
                states.resize(idx + 1, 0);
            }
            states[idx] = object.state.state;
        }
    }
    (!states.is_empty()).then_some(states)
}

/// Deterministic `SimV7Host` backed by an authoritative snapshot of the ECS
/// world plus live `ModComponentTables` and `ModKvStore`.
pub(crate) struct WorldSimV7Host<'a> {
    now: u64,
    paused: bool,
    game: Game,
    actors: &'a BTreeMap<u32, ActorSnap>,
    door_states: Option<&'a [u8]>,
    level: &'a super::Level,
    book: &'a rules::RuleBook,
    scripts_state: &'a crate::script::State,
    mod_ids: &'a BTreeMap<u32, String>,
    mod_settings: &'a ModSettings,
    mod_weapon_sets: &'a ModWeaponSets,
    components: &'a mut crate::components::ModComponentTables,
    mod_kv: &'a mut crate::kv::ModKvStore,
    pending_cmds: Vec<(u32, ValidatedSimCmd)>,
}

impl<'a> WorldSimV7Host<'a> {
    #[allow(clippy::too_many_arguments)]
    fn new(
        now: u64,
        paused: bool,
        actors: &'a BTreeMap<u32, ActorSnap>,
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
        }
    }

    fn take_cmds(&mut self) -> Vec<(u32, ValidatedSimCmd)> {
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

    fn build_weapon_view(&self, sheet: &Sheet, hand: u8) -> WeaponView {
        let Some(weapon) = sheet.weapons[usize::from(hand)] else {
            return WeaponView::default();
        };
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
            reserved: 0,
        }
    }
}

impl SimV7Host for WorldSimV7Host<'_> {
    fn is_paused(&self) -> bool {
        self.paused
    }

    fn list_active_combatants(&self, out: &mut Vec<CombatantEntry>) {
        out.clear();
        let anchor = self.party_anchor();
        for snap in self.actors.values() {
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
            if snap.avatar.is_some() || snap.fighter.mind.driver.is_some() {
                flags |= combatant_flags::PLAYER_CONTROLLED;
            }
            out.push(CombatantEntry {
                entity_id: snap.id.0,
                side_flags: flags,
                faction: snap.side.faction,
                pad: 0,
            });
        }
    }

    fn read_actor_summary(&self, entity_id: u32) -> Option<SimActorSummary> {
        let snap = self.actors.get(&entity_id)?;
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
        } else if let Some(anchor) = self.party_anchor()
            && self.relation_between(anchor, snap) == Relation::Hostile
        {
            af |= actor_flags::HOSTILE_TO_PARTY;
        }
        if f.mind.moving || math::flat_length(snap.vel_m) > 0.1 {
            af |= actor_flags::MOVING;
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
        if self
            .scripts_state
            .talk
            .conversations
            .iter()
            .any(|c| c.owner.0 == entity_id || c.pc.0 == entity_id || c.asker.0 == entity_id)
        {
            af |= actor_flags::IN_CONVERSATION;
        }
        let main = sheet.main_weapon();
        let off = sheet.weapons[1];
        let queue_len = self
            .scripts_state
            .actions
            .get(&entity_id)
            .map_or(0, |q| q.len().min(usize::from(u16::MAX)) as u16);
        let driver_seat = snap.avatar.or(f.mind.driver).map_or(u8::MAX, |seat| seat.0);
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
        let snap = self.actors.get(&entity_id)?;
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
        if let Some(target_id) = f.target
            && let Some(target) = self.actors.get(&target_id.0)
        {
            for other in self.actors.values() {
                if other.id == snap.id || other.id == target.id || !other.fighter.alive() {
                    continue;
                }
                if self.relation_between(snap, other) == Relation::Party
                    && other.fighter.target == Some(target.id)
                    && math::length(math::sub(other.pos_m, target.pos_m)) <= 3.5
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
            self.build_weapon_view(sheet, 0),
            self.build_weapon_view(sheet, 1),
        ];

        // The sheet as it is now already counts the lasting attack effects
        // in `attack`, beside a battle stim's bonus and Slow's penalty.
        let attack_effect_mod = i16::from(sheet.attack);
        let damage_effect_mod = f.effects.sum(Modifies::Damage, self.now).clamp(-1000, 1000) as i16;
        let force_resistance = f
            .effects
            .sum(Modifies::ForceResistance, self.now)
            .clamp(0, i32::from(u16::MAX)) as u16;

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
            sneak_attack_dice: passive::best_tier(&sheet.feats, &feats::SNEAK_ATTACK) as u8,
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
            reserved: [0; 2],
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
                if let Some(owner) = bag_owner {
                    if item.holder != owner {
                        continue;
                    }
                } else {
                    let holder_in_party = self.actors.get(&item.holder).is_some_and(|a| a.in_party);
                    if !holder_in_party {
                        continue;
                    }
                }
                let Some(facts) = self.scripts_state.item_facts(catalog, &item.template) else {
                    continue;
                };
                let Some((kind, spell_row)) = classify_item_consumable(facts) else {
                    continue;
                };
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
                    stack_count: item.stack,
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
        let sb = self.actors.get(&b)?;
        let code = match self.relation_between(sa, sb) {
            Relation::Itself => relation::ITSELF,
            Relation::Party => relation::PARTY,
            Relation::Hostile => relation::HOSTILE,
            Relation::Outsider { .. } => relation::OUTSIDER,
        };
        Some(code)
    }

    fn has_los(&self, a: u32, b: u32) -> Option<bool> {
        let sa = self.actors.get(&a)?;
        let sb = self.actors.get(&b)?;
        if sa.id == sb.id {
            return Some(true);
        }
        Some(
            self.level
                .sees(self.door_states, sa.eye_units, sb.chest_units),
        )
    }

    fn distance_m(&self, a: u32, b: u32) -> Option<f32> {
        let sa = self.actors.get(&a)?;
        let sb = self.actors.get(&b)?;
        Some(math::length(math::sub(sb.pos_m, sa.pos_m)))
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
        let sb = self.actors.get(&target).unwrap_or(sa);
        let side_a = RoundSide {
            sheet: &sa.effective,
            creature: sa.creature_model,
        };
        let side_b = RoundSide {
            sheet: &sb.effective,
            creature: sb.creature_model,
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
                let ans = if swing != rounds::NONE {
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
        let Some(table_idx) = self
            .components
            .descriptors()
            .iter()
            .position(|d| d.mod_index == mod_index && d.local_index == comp_index)
        else {
            return Err(SIM_ERR_PERMISSION);
        };
        Ok(self
            .components
            .get(table_idx, SimId(entity_id))
            .map(|b| b.to_vec()))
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

    fn emit_sim_cmd(&mut self, mod_index: u32, cmd: ValidatedSimCmd) -> Result<(), i32> {
        if self.paused && !cmd.pause_safe() {
            return Err(SIM_ERR_PAUSED_FORBIDDEN);
        }
        self.pending_cmds.push((mod_index, cmd));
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
pub(crate) fn apply_sim_cmds(
    world: &mut World,
    cmds: Vec<(u32, ValidatedSimCmd)>,
    now: u64,
    paused: bool,
) {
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
            ValidatedSimCmd::SetNavGoal(c) => {
                exec_set_nav_goal(world, &actors_by_id, c);
            }
            ValidatedSimCmd::CancelNavGoal(c) => {
                world.resource_mut::<ModNavGoals>().0.remove(&c.actor);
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
                if let Some(&entity) = actors_by_id.get(&c.actor)
                    && let Some(mut fighting) = world.entity_mut(entity).get_mut::<Fighting>()
                    && fighting.0.alive()
                {
                    let clamped = c.until_ms.min(now.saturating_add(MAX_TEMP_MOD_DURATION_MS));
                    fighting.0.combat_until = clamped;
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
    let Some(tgt_f) = world.get::<Fighting>(tgt_ent) else {
        return;
    };
    if !att_f.0.alive() || !tgt_f.0.alive() {
        return;
    }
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
    let pre = PreResolved {
        damage,
        damage_type,
        delivery: u8_to_delivery(c.delivery),
        outcome,
        weapon_like: c.flags & blow_flags::WEAPON_LIKE != 0,
        triggers_shields: c.flags & blow_flags::TRIGGERS_SHIELDS != 0,
        stages_death: c.flags & blow_flags::STAGES_DEATH != 0,
        scales_difficulty: c.flags & blow_flags::SCALES_DIFFICULTY != 0,
        mitigated: c.flags & blow_flags::MITIGATED != 0,
        shield_drain: if landed { c.shield_drain } else { 0 },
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
    let tgt_pos = tgt_ent.and_then(|e| world.get::<Player>(e).map(|p| p.0.origin));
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
        });
    }
    if let Some(tgt_ent) = tgt_ent
        && c.answer_row < blows::ROWS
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
    let defender_grip = tgt_ent.map_or(super::ground_nav::WeaponGripStyle::Unarmed, |e| {
        super::ground_nav::grip_of_entity(world, e, now, &book)
    });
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
            let paid = world
                .entity_mut(caster_ent)
                .get_mut::<Fighting>()
                .is_some_and(|mut f| effects::pay_with_rules(&mut f.0, cost * 100, now, &book));
            if !paid {
                return;
            }
        }
    }
    let target_id = if c.target == NO_ID {
        c.caster
    } else {
        c.target
    };
    let at = if c.flags & cast_flags::AT_POINT != 0 || c.target == NO_ID {
        c.target_pos
    } else {
        actors
            .get(&target_id)
            .and_then(|&e| world.get::<Player>(e))
            .map_or(c.target_pos, |p| math::scale(p.0.origin, UNIT))
    };
    if let Some(mut f) = world.entity_mut(caster_ent).get_mut::<Fighting>() {
        f.0.combat_until = f.0.combat_until.max(now + crate::combat::COMBAT_MS);
    }
    let cast = Cast {
        caster: ObjectId(c.caster),
        row: c.spell_row,
        target: ObjectId(target_id),
        at,
        caught: vec![ObjectId(target_id)],
        rolled: Vec::new(),
    };
    if level.scripts().is_none() {
        world
            .resource_mut::<super::scripts::ShapedCasts>()
            .0
            .push(cast);
    } else {
        world.resource_mut::<super::scripts::Casts>().0.push(cast);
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
            hit_ms: HALF_ROUND_MS,
            duration_ms: DEFAULT_EXCHANGE_DURATION_MS as u16,
            flags: 0,
            bolt_style: 0,
            bolt_color: 0,
        });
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
    let mut spell_row = c.spell_row;
    if !free {
        let level = world.resource::<Static>().0.clone();
        let mut scripts = world.resource_mut::<super::scripts::Scripts>();
        if let Some(template) = scripts
            .state
            .items
            .get(&c.item_id)
            .map(|i| i.template.clone())
        {
            if spell_row == 0
                && let Some(library) = level.scripts()
                && let Some(facts) = scripts.state.item_facts(library.items(), &template)
                && let Some(spell) = facts.spell
            {
                spell_row = spell.row;
            }
            let remove_item = if let Some(mut item) = scripts.state.items.get_mut(&c.item_id) {
                if item.infinite {
                    false
                } else if item.stack > 1 {
                    item.stack -= 1;
                    false
                } else {
                    true
                }
            } else {
                return;
            };
            if remove_item {
                scripts.state.items.remove(&c.item_id);
            }
            scripts.invalidate_goods();
        } else if spell_row != 0 {
            world
                .resource_mut::<super::scripts::Spent>()
                .0
                .push((SimId(c.actor), spell_row));
        } else {
            return;
        }
    }
    if spell_row != 0 {
        let target_id = if c.target == NO_ID { c.actor } else { c.target };
        let at = actors
            .get(&target_id)
            .and_then(|&e| world.get::<Player>(e))
            .map_or([0.0; 3], |p| math::scale(p.0.origin, UNIT));
        world.resource_mut::<super::scripts::Casts>().0.push(Cast {
            caster: ObjectId(c.actor),
            row: spell_row,
            target: ObjectId(target_id),
            at,
            caught: vec![ObjectId(target_id)],
            rolled: Vec::new(),
        });
        let now = world.resource::<Clock>().time_ms;
        let tick = world.resource::<Clock>().tick;
        let book = Arc::clone(&world.resource::<RuleBookRes>().0);
        let attacker_grip = super::ground_nav::grip_of_entity(world, actor_ent, now, &book);
        let defender_grip = actors
            .get(&target_id)
            .copied()
            .map_or(super::ground_nav::WeaponGripStyle::Unarmed, |e| {
                super::ground_nav::grip_of_entity(world, e, now, &book)
            });
        let kind = if crate::combat::grenades::is_grenade(spell_row) {
            super::ground_nav::CombatExchangeKind::GrenadeThrow
        } else {
            super::ground_nav::CombatExchangeKind::ItemUse
        };
        world
            .resource_mut::<super::ground_nav::ActiveCombatExchanges>()
            .push(super::ground_nav::CombatExchange {
                exchange_id: 0,
                kind,
                attacker: SimId(c.actor),
                defender: super::ground_nav::opt_sim_id(c.target),
                swing_row: spell_row,
                answer_row: rounds::NONE,
                attacker_grip,
                defender_grip,
                start_tick: tick,
                start_ms: now,
                hit_ms: HALF_ROUND_MS,
                duration_ms: DEFAULT_EXCHANGE_DURATION_MS as u16,
                flags: 0,
                bolt_style: 0,
                bolt_color: 0,
            });
    }
}

fn exec_set_nav_goal(
    world: &mut World,
    actors: &BTreeMap<u32, Entity>,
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
    let point = if c.flags & nav_flags::USE_TARGET_ENTITY != 0 && c.target != NO_ID {
        if let Some(&tgt_ent) = actors.get(&c.target)
            && let Some(p) = world.get::<Player>(tgt_ent)
        {
            p.0.origin
        } else {
            return;
        }
    } else {
        if !c.point_m.iter().all(|v| v.is_finite()) {
            return;
        }
        math::scale(c.point_m, 1.0 / UNIT)
    };
    let range_m = if c.range_m.is_finite() {
        c.range_m.clamp(0.1, 100.0)
    } else {
        1.5
    };
    let range = range_m / UNIT;
    let run = c.flags & nav_flags::RUN != 0;
    let target = (c.flags & nav_flags::USE_TARGET_ENTITY != 0 && c.target != NO_ID)
        .then_some(SimId(c.target));
    let face_target = c.flags & nav_flags::FACE_TARGET != 0;
    world.resource_mut::<ModNavGoals>().0.insert(
        c.actor,
        super::ground_nav::NavGoalEntry {
            goal: Goal { point, range, run },
            target,
            face_target,
        },
    );
}

fn exec_advance_script_action(world: &mut World, c: sim_core::hooks::SimCmdAdvanceScriptAction) {
    let mut scripts = world.resource_mut::<super::scripts::Scripts>();
    match c.status {
        advance_status::CLEAR_ALL => {
            scripts.state.actions.remove(&c.actor);
            scripts.state.goals.remove(&c.actor);
            scripts.state.intents.remove(&c.actor);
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
            scripts.state.intents.remove(&c.actor);
        }
        _ => {}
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

fn exec_switch_weapon_set(
    world: &mut World,
    actors: &BTreeMap<u32, Entity>,
    c: sim_core::hooks::SimCmdSwitchWeaponSet,
    now: u64,
) {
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
    let level = world.resource::<Static>().0.clone();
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
    if in_combat && let Some(mut f) = world.entity_mut(actor_ent).get_mut::<Fighting>() {
        f.0.weapon_wait_ms = f.0.weapon_wait_ms.max(0) + crate::combat::SWAP_MS;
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
    if c.flags & pause_flags::RESUME != 0 {
        let owned = world.resource::<ModPauseState>().owner_mod == Some(mod_index);
        let cleared = {
            let mut party = world.resource_mut::<super::party::PartyState>();
            if party.paused_by.is_some() && (c.flags & pause_flags::FORCE != 0 || owned) {
                party.paused_by = None;
                true
            } else {
                false
            }
        };
        if cleared {
            let mut mod_pause = world.resource_mut::<ModPauseState>();
            mod_pause.owner_mod = None;
            mod_pause.reason_tag = None;
        }
        return;
    }
    let seat = if c.caller_seat < seat_count.max(1) {
        Seat(c.caller_seat)
    } else {
        super::LEADER_SEAT
    };
    let did_set = {
        let mut party = world.resource_mut::<super::party::PartyState>();
        let should_set = party.paused_by.is_none() || (c.flags & pause_flags::FORCE != 0);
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
/// off. The host removes the temporary round modifiers the mod put on
/// characters (`MOD_ROUND_SPELL` effects whose `third` is `mod_index`) and
/// every energy shield a mod gave. It also drops every navigation goal that
/// mods set, and forgets that the mod requested the current pause. The game
/// stays paused until a player resumes it.
///
/// Shields and navigation goals do not record which mod set them. Another
/// active mod that set some loses them too and sets them again on its next
/// tick.
pub(crate) fn cleanup_deactivated_mod(world: &mut World, mod_index: u16) {
    world.resource_mut::<ModNavGoals>().0.clear();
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
    let mut mod_pause = world.resource_mut::<ModPauseState>();
    if mod_pause.owner_mod == Some(u32::from(mod_index)) {
        mod_pause.owner_mod = None;
        mod_pause.reason_tag = None;
    }
}

/// Runs `kjk_on_mode_change(ctx_ptr, is_active)` for each `(mod_index, is_active, is_initial)`
/// transition detected during `Stage::ModModeSwitch`.
pub(crate) fn dispatch_mode_changes(
    world: &mut World,
    transitions: &[(u16, bool, bool)],
    now: u64,
    tick: u64,
    paused: bool,
) {
    if transitions.is_empty() {
        return;
    }
    // Always perform host cleanup on deactivation even if the mod has no hook.
    for &(mod_index, is_active, _) in transitions {
        if !is_active {
            cleanup_deactivated_mod(world, mod_index);
        }
    }
    if world.resource::<Hooks>().mode_change.is_empty() {
        return;
    }
    let actors = ActorSnap::from_world(world, now);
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
    let cmds = {
        let hooks = world.resource::<Hooks>();
        let scripts = world.resource::<super::scripts::Scripts>();
        let settings = world.resource::<ModSettings>();
        let weapon_sets = world.resource::<ModWeaponSets>();
        let mut host = WorldSimV7Host::new(
            now,
            paused,
            &actors,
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
            for (key, hook) in hooks.mode_change.keyed() {
                if key.mod_index == u32::from(mod_index) {
                    hook.on_mode_change(&ctx, is_active, &mut host);
                }
            }
        }
        host.take_cmds()
    };
    world.insert_resource(components);
    world.insert_resource(mod_kv);
    apply_sim_cmds(world, cmds, now, paused);
}

/// Runs live (unpaused) `Action::Mod` hooks and active `kjk_combat_tick` hooks
/// during `Stage::ModCombat`.
pub(crate) fn run_mod_combat_stage(world: &mut World) {
    let clock = world.resource::<Clock>();
    let now = clock.time_ms;
    let tick = clock.tick;
    let dt_ms = clock.msec;

    let has_mod_actions = !world.resource::<Hooks>().action.is_empty()
        && world
            .resource::<Inputs>()
            .0
            .actions()
            .iter()
            .any(|(_, a)| matches!(a, Action::Mod { .. }));

    let scene_held = world.resource::<super::scene::Held>().world;
    let in_minigame = world.resource::<super::minigame::Minigame>().0.is_some();
    let in_pazaak = !world.resource::<super::Tabled>().0.is_empty();
    let active_combat_mods: Vec<u16> = if scene_held || in_minigame || in_pazaak {
        Vec::new()
    } else {
        let hooks = world.resource::<Hooks>();
        let modes = world.resource::<super::modes::ActiveSimModes>();
        if hooks.combat_tick.is_empty() {
            Vec::new()
        } else {
            hooks
                .sim_modes
                .iter()
                .filter(|spec| spec.combat_action && modes.is_spec_active(spec))
                .map(|spec| spec.mod_index)
                .collect()
        }
    };

    if !has_mod_actions && active_combat_mods.is_empty() {
        return;
    }

    let actors = ActorSnap::from_world(world, now);
    let door_states = collect_door_states(world);
    let level = world.resource::<Static>().0.clone();
    let book = Arc::clone(&world.resource::<RuleBookRes>().0);

    // 1. Live (non-paused) `Action::Mod` dispatch with full ABI v7 `SimV7Host`.
    if has_mod_actions {
        let actions: Vec<(Seat, Action)> = world
            .resource::<Inputs>()
            .0
            .actions()
            .iter()
            .filter(|(_, a)| matches!(a, Action::Mod { .. }))
            .cloned()
            .collect();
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
            door_states.as_deref(),
            now,
            false,
        );
    }

    if active_combat_mods.is_empty() {
        return;
    }

    // Re-snapshot actors only if `Action::Mod` ran and could have mutated state.
    let actors = if has_mod_actions {
        ActorSnap::from_world(world, now)
    } else {
        actors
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
        ..CombatStepCtx::default()
    };

    let mut components = world
        .remove_resource::<crate::components::ModComponentTables>()
        .expect("ModComponentTables resource missing");
    let mut mod_kv = world
        .remove_resource::<crate::kv::ModKvStore>()
        .expect("ModKvStore resource missing");
    let cmds = {
        let hooks = world.resource::<Hooks>();
        let scripts = world.resource::<super::scripts::Scripts>();
        let settings = world.resource::<ModSettings>();
        let weapon_sets = world.resource::<ModWeaponSets>();
        let mut host = WorldSimV7Host::new(
            now,
            false,
            &actors,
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
        for (key, hook) in hooks.combat_tick.keyed() {
            if active_combat_mods
                .iter()
                .any(|&idx| u32::from(idx) == key.mod_index)
            {
                hook.combat_tick(&ctx, &mut host);
            }
        }
        host.take_cmds()
    };
    world.insert_resource(components);
    world.insert_resource(mod_kv);
    apply_sim_cmds(world, cmds, now, false);
}

/// Runs `Action::Mod` hooks during a zero-dt paused step (`Stage::ModPausedActions`)
/// with full ABI v7 `SimV7Host` (`paused = true`, enforcing `pause_safe()`).
pub(crate) fn run_paused_mod_actions(world: &mut World, actions: &[(Seat, Action)], now: u64) {
    let has_matching = {
        let hooks = world.resource::<Hooks>();
        if hooks.action.is_empty() || hooks.pause_actions.is_empty() {
            false
        } else {
            actions.iter().any(|(_, a)| {
                matches!(
                    a,
                    Action::Mod { mod_index, tag, .. }
                        if hooks.action_passes_break(*mod_index, *tag)
                )
            })
        }
    };
    if !has_matching {
        return;
    }
    let actors = ActorSnap::from_world(world, now);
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
        door_states.as_deref(),
        now,
        true,
    );
}

fn run_mod_actions_with_v7(
    world: &mut World,
    actions: &[(Seat, Action)],
    extras: &BTreeMap<Seat, u64>,
    actors: &BTreeMap<u32, ActorSnap>,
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
        for (seat, action) in actions {
            let Action::Mod {
                mod_index,
                tag,
                payload,
            } = action
            else {
                continue;
            };
            if paused && !hooks.action_passes_break(*mod_index, *tag) {
                continue;
            }
            let Some(own) = actors
                .values()
                .find(|a| a.avatar == Some(*seat))
                .map(|a| a.id)
            else {
                continue;
            };
            let actor = super::acting_body(*seat, own, lent);
            let target = actors
                .get(&actor.0)
                .and_then(|a| a.fighter.target)
                .map(|t| ObjectId(t.0));
            let extra = extras.get(seat).copied().unwrap_or(0);
            crate::hooks::run_mod_action_v7(
                hooks,
                *mod_index,
                *tag,
                payload,
                ObjectId(actor.0),
                target,
                extra,
                &mut next_effect,
                &mut applied_out,
                &mut removed_out,
                &mut host,
                now,
            );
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
    spec.combat_action && modes.is_spec_active(spec)
}
