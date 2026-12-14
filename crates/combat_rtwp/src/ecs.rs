//! Native ECS host and [`sim_world::StagePlugin`] for Classic KOTOR combat.
//!
//! Classic runs directly against `sim_world` components and resources in
//! `Stage::ModModeSwitch`, `Stage::ModPausedActions`, and `Stage::ModCombat`.
//! Actor queries read from a tick-start snapshot so earlier actors in the loop
//! do not expose mid-tick `Fighting` or `Player` edits to later actors.

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use collision::UNIT;
use mod_abi::sim_v7::{
    CombatSheetView, CombatStepCtx, CombatantEntry, ConsumableEntry, ExtraDamageView,
    ModCombatExchangeEntry, ModCombatLogEntry, ModFloatingFeedbackEntry, ModeChangeCtx, OnHitView,
    RoundAnimResult, ScriptQueueHead, SimActorSummary, SimCmdApplyTempRoundMod,
    SimCmdDealCombatBlow, SimCmdPlayCombatExchange, SimCmdRequestPause, SimCmdSetNavGoal,
    SimSettingValue, ValidatedSimCmd, WeaponView, actor_flags, blow_flags, cc_flags,
    combat_ctx_flags, combatant_flags, consumable_flags, consumable_kind, exchange_flags,
    mode_change_flags, nav_flags, pause_flags, relation, sheet_flags, temp_mod_flags, weapon_flags,
    weapon_flags_ext,
};
use mod_abi::wasm::{
    SIM_ERR_INVALID_CMD, SIM_ERR_NOT_FOUND, SIM_ERR_PAUSED_FORBIDDEN, SIM_ERR_PERMISSION,
};
use mod_abi::{ActionCtx, NO_ID};
use sim_core::SimId;
use sim_core::hooks::{
    MOD_NOTICE_TAG_COMBAT_LOG, MOD_NOTICE_TAG_FLOATING_FEEDBACK, MOD_NOTICE_TAG_PAUSE_REASON,
};
use sim_world::classic_bridge::{
    CREATURE_SIZE_MEDIUM, DEFAULT_EXCHANGE_DURATION_MS, MAX_EXCHANGE_DURATION_MS,
    MAX_MOD_BLOW_DAMAGE, MAX_TEMP_ATTACKS_DELTA, MAX_TEMP_MOD_DELTA, MAX_TEMP_MOD_DURATION_MS,
    MAX_TEMP_SHIELD_POINTS, delivery_to_u8, u8_to_delivery, weapon_reach_m,
};
use sim_world::combat::blows;
use sim_world::combat::damage::{FriendlyFire, PreResolved, Relation, Source};
use sim_world::combat::effects::{self, ALL_SAVES, Lasting, MOD_ROUND_SPELL, Modifies};
use sim_world::combat::fighter::{Life, Outcome};
use sim_world::combat::force as sim_force;
use sim_world::combat::gear;
use sim_world::combat::idle::{Acting, ActingOrigin};
use sim_world::combat::items::{self, Shielded};
use sim_world::combat::passive::{self, Game};
use sim_world::combat::rounds::{self, Answer, HALF_ROUND_MS, Round, Side as RoundSide};
use sim_world::combat::sheet::{
    Ability, Blaster, DAMAGE_TYPES, Delivery, Sheet, build, feats, flags as sheet_fl,
};
use sim_world::combat::{COMBAT_MS, Sheath};
use sim_world::ground_nav::{
    ActiveCombatExchanges, CombatExchange, CombatExchangeKind, EXCHANGE_FLAG_DEFLECTED, Goal,
    ModFacingGoals, ModNavGoals, NavGoalEntry, WeaponGripStyle, classify_exchange_kind, opt_sim_id,
    walks_or_runs_motion,
};
use sim_world::mod_state::{
    DamageTaken, Feedback, InCombat, MAX_BUFFERED_MOD_RECORDS, ModCombatExchangeBuffer,
    ModCombatLogBuffer, ModFloatingFeedbackBuffer, ModPauseState, ModSettings, ModWeaponSets,
    NextEffectId, PendingFeedback, SeatsHeld, push_capped,
};
use sim_world::modes::ActiveSimModes;
use sim_world::notice::{ModNoticeSink, Notice, Notices};
use sim_world::object::{
    Object, ObjectData, ObjectKind, Side, Standing, relation as module_relation,
};
use sim_world::party::PartyState;
use sim_world::stages::{Stage, StagePlugin, StagePluginSet, StageSet};
use sim_world::{
    Avatar, BashableRegard, ClassicInputAction, ClassicScriptCmd, ClassicScriptQueue,
    ClassicStepView, Clock, CombatLevel, FactionReputation, Fighter, Fighting, Hit, Hits, Id,
    LEADER_SEAT, ModComponentTables, ModKvStore, PartyLeader, Player, PlayerSheet, Regard,
    RuleBookRes, SceneHeld, Seat, SeatInputs, body_of, bulk_of, chest_of, eye, in_party, keyed_by,
    math, personal_space_of, seat_of, sheet_of,
};

use combat_rtwp_types::{ClassicAction, MOD_ID, MOD_INDEX, UseConsumable, use_consumable_flags};

use crate::host::Host;
use crate::{Rules, actions, combat_tick, on_action, on_mode_change};

/// [`StagePlugin`] that wires Classic KOTOR real-time-with-pause combat into
/// `Stage::ModModeSwitch`, `Stage::ModPausedActions`, and `Stage::ModCombat`.
pub struct ClassicCombatPlugin;

impl StagePlugin for ClassicCombatPlugin {
    fn name(&self) -> &'static str {
        "combat_rtwp"
    }

    fn register_systems(&self, schedule: &mut Schedule) {
        schedule.add_systems(
            on_mode_change_system
                .in_set(StageSet(Stage::ModModeSwitch))
                .in_set(StagePluginSet(Stage::ModModeSwitch)),
        );
        schedule.add_systems(
            paused_actions_system
                .in_set(StageSet(Stage::ModPausedActions))
                .in_set(StagePluginSet(Stage::ModPausedActions)),
        );
        schedule.add_systems(
            mod_combat_system
                .in_set(StageSet(Stage::ModCombat))
                .in_set(StagePluginSet(Stage::ModCombat)),
        );
    }

    fn needs_mod_combat_flush(&self) -> bool {
        true
    }
}

type WorldEntityQuery<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Id,
        Option<&'static Avatar>,
        Option<&'static Object>,
        Option<&'static mut Player>,
        Option<&'static mut Fighting>,
        Option<&'static PlayerSheet>,
    ),
>;

#[derive(SystemParam)]
struct ClassicReadResources<'w> {
    clock: Res<'w, Clock>,
    level: Res<'w, CombatLevel>,
    book: Res<'w, RuleBookRes>,
    party_leader: Res<'w, PartyLeader>,
    reputation: Res<'w, FactionReputation>,
    regard_factions: Res<'w, BashableRegard>,
    seat_inputs: Res<'w, SeatInputs>,
    seats_held: Res<'w, SeatsHeld>,
    in_combat: Res<'w, InCombat>,
    damage_taken: Res<'w, DamageTaken>,
    scene_held: Res<'w, SceneHeld>,
    modes: Res<'w, ActiveSimModes>,
    mod_settings: Res<'w, ModSettings>,
    mod_weapon_sets: Res<'w, ModWeaponSets>,
}

#[derive(SystemParam)]
struct ClassicWriteResources<'w> {
    components: ResMut<'w, ModComponentTables>,
    mod_kv: ResMut<'w, ModKvStore>,
    hits: ResMut<'w, Hits>,
    combat_log: ResMut<'w, ModCombatLogBuffer>,
    floating_feedback: ResMut<'w, ModFloatingFeedbackBuffer>,
    pending_feedback: ResMut<'w, PendingFeedback>,
    exchange_buffer: ResMut<'w, ModCombatExchangeBuffer>,
    active_exchanges: ResMut<'w, ActiveCombatExchanges>,
    nav_goals: ResMut<'w, ModNavGoals>,
    facing_goals: ResMut<'w, ModFacingGoals>,
    party: ResMut<'w, PartyState>,
    mod_pause: ResMut<'w, ModPauseState>,
    notices: ResMut<'w, Notices>,
    next_effect: ResMut<'w, NextEffectId>,
    step_view: ResMut<'w, ClassicStepView>,
    script_queue: ResMut<'w, ClassicScriptQueue>,
}

/// Read-only tick-start snapshot of one fighting character.
struct ActorSnap {
    entity: Entity,
    id: SimId,
    avatar: Option<Seat>,
    is_object: bool,
    pos_m: [f32; 3],
    vel_m: [f32; 3],
    origin_units: [f32; 3],
    has_player: bool,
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

/// Read-only tick-start snapshot of one non-fighting door or placeable.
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

/// Tick-start world snapshot built from the ECS entity query.
struct EcsSnapshot {
    actors: BTreeMap<u32, ActorSnap>,
    objects: BTreeMap<u32, ObjectTargetSnap>,
    all_ids: BTreeSet<u32>,
    door_states: Option<Vec<u8>>,
}

impl EcsSnapshot {
    fn from_query(
        entities: &WorldEntityQuery<'_, '_>,
        read: &ClassicReadResources<'_>,
        now: u64,
    ) -> Self {
        let lent = read.party_leader.0;
        let book = &read.book.0;
        let regard = Regard::of(
            read.level.repute.as_ref(),
            &read.reputation.0,
            &read.regard_factions.0,
        );
        let mut actors = BTreeMap::new();
        let mut objects = BTreeMap::new();
        let mut all_ids = BTreeSet::new();
        let mut door_object_states: Vec<(u32, sim_world::ObjectState)> = Vec::new();

        for (entity, id, avatar, object, player, fighting, player_sheet) in entities.iter() {
            all_ids.insert(id.0.0);
            if let Some(obj) = object {
                door_object_states.push((obj.index, obj.state));
            }
            if let Some(fighting) = fighting {
                let worn = sheet_of(player_sheet, object);
                let effective = effects::sheet_now_with_rules(worn, &fighting.0, now, book);
                let facts = object.and_then(|o| o.facts.clone());
                let bulk = bulk_of(facts.as_deref());
                let (pos_m, vel_m, origin_units, has_player, yaw_deg, eye_units, chest_units) =
                    match player {
                        Some(p) => (
                            math::scale(p.0.origin, UNIT),
                            math::scale(p.0.velocity, UNIT),
                            p.0.origin,
                            true,
                            p.0.view[1],
                            eye(&p.0),
                            chest_of(&p.0, bulk),
                        ),
                        None => ([0.0; 3], [0.0; 3], [0.0; 3], false, 0.0, [0.0; 3], [0.0; 3]),
                    };
                let personal_space_m =
                    personal_space_of(object.and_then(|o| o.facts.as_deref())).max(0.25);
                let actor_in_party = in_party(avatar, &fighting.0);
                let faction = fighting.0.faction.unwrap_or(effective.faction);
                let side = Side {
                    id: id.0.0,
                    faction,
                    party: actor_in_party,
                };
                let creature_model = facts.as_ref().is_some_and(|f| {
                    f.strike.is_some() || f.body.as_ref().is_some_and(|b| b.bulk.is_some())
                });
                let controlling_seat = keyed_by(avatar.map(|a| a.0), id.0, lent);
                let manual_move = controlling_seat.is_some_and(|seat| {
                    read.seat_inputs
                        .get(seat)
                        .is_some_and(|cmd| cmd.forward != 0 || cmd.right != 0)
                });
                actors.insert(
                    id.0.0,
                    ActorSnap {
                        entity,
                        id: id.0,
                        avatar: avatar.map(|a| a.0),
                        is_object: object.is_some(),
                        pos_m,
                        vel_m,
                        origin_units,
                        has_player,
                        eye_units,
                        chest_units,
                        yaw_deg,
                        personal_space_m,
                        fighter: fighting.0,
                        worn,
                        effective,
                        facts,
                        in_party: actor_in_party,
                        side,
                        creature_model,
                        manual_move,
                    },
                );
            } else if let Some(obj) = object
                && let Some(facts) = obj.facts.clone()
                && matches!(facts.kind, ObjectKind::Door | ObjectKind::Placeable)
            {
                let bashable = obj.state.bashable(&facts)
                    && (facts.kind != ObjectKind::Door || obj.state.state == 0);
                let attackable = regard.attacks(id.0, &facts, &obj.state);
                let alive = !obj.state.broken(&facts) && (bashable || attackable);
                let (hp, max_hp) = obj
                    .state
                    .hit_points(&facts)
                    .map_or((0, 0), |(cur, most)| (cur * 100, most * 100));
                let faction = read
                    .regard_factions
                    .0
                    .get(&id.0.0)
                    .copied()
                    .unwrap_or(facts.faction);
                objects.insert(
                    id.0.0,
                    ObjectTargetSnap {
                        id: id.0,
                        entity_index: obj.index,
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
        }

        let door_states = read.level.states(
            door_object_states
                .iter()
                .map(|(index, state)| (*index, state)),
        );

        Self {
            actors,
            objects,
            all_ids,
            door_states,
        }
    }
}

/// Deferred ECS mutation to `Fighting` or `Player`, replayed in exact emission
/// order after `on_action` or `combat_tick` finishes so actor-loop reads stay
/// snapshot-isolated.
pub(crate) enum DeferredActorMut {
    ReadyWeapon(Entity),
    SetTarget {
        entity: Entity,
        target: Option<SimId>,
    },
    SetCombatUntil {
        entity: Entity,
        until_ms: u64,
        ready: bool,
    },
    ExtendCombatUntil {
        entity: Entity,
        until_ms: u64,
    },
    FaceTarget {
        actor: Entity,
        target_pos: [f32; 3],
    },
    ClearWalker(Entity),
    PlayExchangeVisual {
        attacker: Entity,
        target: Option<(Entity, bool)>,
        target_pos: Option<[f32; 3]>,
        cmd: SimCmdPlayCombatExchange,
    },
    ApplyTempRoundMod {
        entity: Entity,
        first_id: u32,
        until: u64,
        changes: Vec<(Modifies, u8, i16)>,
        shield_delta: i16,
        flags: u32,
        actor_id: u32,
    },
}

fn ready_weapon(fighter: &mut Fighter, sheet: &Sheet) {
    if !fighter.alive() {
        return;
    }
    let has_saber = sheet
        .weapons
        .iter()
        .flatten()
        .any(|w| matches!(w.delivery, Delivery::Saber(_)));
    if matches!(fighter.sheath, Sheath::Holstered | Sheath::Holstering) {
        fighter.sheath = Sheath::Fight;
    }
    if has_saber {
        fighter.saber.on = true;
    }
}

fn apply_deferred_muts(
    entities: &mut WorldEntityQuery<'_, '_>,
    muts: Vec<DeferredActorMut>,
    now: u64,
    mod_index: u32,
) {
    for entry in muts {
        match entry {
            DeferredActorMut::ReadyWeapon(entity) => {
                if let Ok((_, _, _, object, _, Some(mut fighting), player_sheet)) =
                    entities.get_mut(entity)
                {
                    let sheet = sheet_of(player_sheet, object);
                    ready_weapon(&mut fighting.0, &sheet);
                }
            }
            DeferredActorMut::SetTarget { entity, target } => {
                if let Ok((_, _, _, _, _, Some(mut fighting), _)) = entities.get_mut(entity) {
                    fighting.0.target = target;
                }
            }
            DeferredActorMut::SetCombatUntil {
                entity,
                until_ms,
                ready,
            } => {
                if let Ok((_, _, _, object, _, Some(mut fighting), player_sheet)) =
                    entities.get_mut(entity)
                {
                    if fighting.0.alive() {
                        fighting.0.combat_until = until_ms;
                    }
                    if ready {
                        let sheet = sheet_of(player_sheet, object);
                        ready_weapon(&mut fighting.0, &sheet);
                    }
                }
            }
            DeferredActorMut::ExtendCombatUntil { entity, until_ms } => {
                if let Ok((_, _, _, _, _, Some(mut fighting), _)) = entities.get_mut(entity) {
                    fighting.0.combat_until = fighting.0.combat_until.max(until_ms);
                }
            }
            DeferredActorMut::FaceTarget { actor, target_pos } => {
                if let Ok((_, _, _, _, Some(mut player), _, _)) = entities.get_mut(actor) {
                    let dx = target_pos[0] - player.0.origin[0];
                    let dy = target_pos[1] - player.0.origin[1];
                    if dx * dx + dy * dy > 1e-4 {
                        player.0.view[1] = math::atan2_deg(dy, dx);
                    }
                }
            }
            DeferredActorMut::ClearWalker(entity) => {
                if let Ok((_, _, _, _, _, Some(mut fighting), _)) = entities.get_mut(entity) {
                    fighting.0.mind.walker = None;
                }
            }
            DeferredActorMut::PlayExchangeVisual {
                attacker,
                target,
                target_pos,
                cmd,
            } => {
                let duration_ms = if cmd.duration_ms == 0 {
                    DEFAULT_EXCHANGE_DURATION_MS
                } else {
                    u32::from(cmd.duration_ms).min(MAX_EXCHANGE_DURATION_MS)
                };
                if let Ok((_, _, _, object, mut player, mut fighting, player_sheet)) =
                    entities.get_mut(attacker)
                {
                    if let (Some(p), Some(b)) = (player.as_mut(), target_pos) {
                        let dx = b[0] - p.0.origin[0];
                        let dy = b[1] - p.0.origin[1];
                        if dx * dx + dy * dy > 1e-4 {
                            p.0.view[1] = math::atan2_deg(dy, dx);
                        }
                    }
                    let sheet = sheet_of(player_sheet, object);
                    if let Some(f) = fighting.as_mut() {
                        if cmd.swing_row < blows::ROWS && f.0.alive() {
                            f.0.acting = Some(Acting {
                                animation: blows::SWING + cmd.swing_row,
                                since: now,
                                ms: duration_ms,
                                origin: ActingOrigin::Combat,
                            });
                        }
                        ready_weapon(&mut f.0, &sheet);
                    }
                }
                if let Some((tgt_ent, true)) = target
                    && let Ok((_, _, _, object, player, Some(mut fighting), player_sheet)) =
                        entities.get_mut(tgt_ent)
                {
                    let sheet = sheet_of(player_sheet, object);
                    ready_weapon(&mut fighting.0, &sheet);
                    let moving = player.as_ref().is_some_and(|p| walks_or_runs_motion(&p.0));
                    if cmd.answer_row < blows::ROWS && !moving && fighting.0.alive() {
                        let base = if cmd.flags & exchange_flags::ANSWER_HURT != 0 {
                            blows::HURT
                        } else {
                            blows::GUARD
                        };
                        let attacking = fighting.0.acting.is_some_and(|a| {
                            a.playing(now)
                                && blows::of(a.animation).is_some_and(|(k, _)| k == blows::SWING)
                        });
                        if !attacking {
                            fighting.0.acting = Some(Acting {
                                animation: base + cmd.answer_row,
                                since: now,
                                ms: duration_ms,
                                origin: ActingOrigin::Combat,
                            });
                        }
                    }
                }
            }
            DeferredActorMut::ApplyTempRoundMod {
                entity,
                first_id,
                until,
                changes,
                shield_delta,
                flags,
                actor_id,
            } => {
                if let Ok((_, _, _, _, _, Some(mut fighting), _)) = entities.get_mut(entity) {
                    let f = &mut fighting.0;
                    if !f.alive() {
                        continue;
                    }
                    for (n, (modifies, of, amount)) in changes.into_iter().enumerate() {
                        let lasting = Lasting {
                            modifies,
                            amount,
                            of,
                            until,
                            spell: MOD_ROUND_SPELL,
                            by: actor_id,
                            id: first_id.wrapping_add(n as u32),
                            at: now,
                            third: mod_index,
                        };
                        effects::add(f, lasting, now);
                    }
                    match shield_delta {
                        0 => {}
                        drain if drain < 0 => {
                            if let Some(shield) = f.pack.shield.as_mut() {
                                shield.drain(drain.unsigned_abs());
                            }
                        }
                        more => {
                            let points = more.unsigned_abs().min(MAX_TEMP_SHIELD_POINTS);
                            match f.pack.shield.as_mut() {
                                Some(s) if s.row == MOD_ROUND_SPELL && s.until > now => {
                                    s.left =
                                        s.left.saturating_add(points).min(MAX_TEMP_SHIELD_POINTS);
                                    s.until = s.until.max(until);
                                }
                                Some(s) if s.until > now && !s.spent() => {}
                                _ => {
                                    f.pack.shield = Some(Shielded::item(
                                        MOD_ROUND_SPELL,
                                        u16::MAX,
                                        points,
                                        until,
                                    ));
                                }
                            }
                        }
                    }
                    if flags & (temp_mod_flags::STUN | temp_mod_flags::FEAR) != 0 {
                        f.force.stunned_until = f.force.stunned_until.max(until);
                        f.force.hold = if flags & temp_mod_flags::STUN != 0 {
                            sim_world::combat::force::Hold::Stun
                        } else {
                            sim_world::combat::force::Hold::Fear
                        };
                    }
                    if flags & temp_mod_flags::KNOCKDOWN != 0 {
                        f.knock_down(now, until.saturating_sub(now));
                    }
                }
            }
        }
    }
}

/// Direct ECS host used by Classic's [`StagePlugin`] systems.
pub(crate) struct EcsHost<'a> {
    now: u64,
    tick: u64,
    paused: bool,
    mod_index: u32,
    snap: &'a EcsSnapshot,
    level: &'a CombatLevel,
    book: &'a rules::RuleBook,
    party_leader: Option<SimId>,
    reputation: &'a sim_world::object::Adjustments,
    seats_held: u8,
    mod_settings: &'a ModSettings,
    mod_weapon_sets: &'a ModWeaponSets,
    components: &'a mut ModComponentTables,
    mod_kv: &'a mut ModKvStore,
    hits: &'a mut Hits,
    combat_log: &'a mut ModCombatLogBuffer,
    floating_feedback: &'a mut ModFloatingFeedbackBuffer,
    pending_feedback: &'a mut PendingFeedback,
    exchange_buffer: &'a mut ModCombatExchangeBuffer,
    active_exchanges: &'a mut ActiveCombatExchanges,
    nav_goals: &'a mut ModNavGoals,
    facing_goals: &'a mut ModFacingGoals,
    party: &'a mut PartyState,
    mod_pause: &'a mut ModPauseState,
    notices: &'a mut Notices,
    next_effect: &'a mut NextEffectId,
    step_view: &'a mut ClassicStepView,
    script_queue: &'a mut ClassicScriptQueue,
    caller_seat: Option<Seat>,
    use_pazaak_busy: bool,
    combatants: OnceCell<Vec<CombatantEntry>>,
    deferred_muts: Vec<DeferredActorMut>,
    notice_sink: ModNoticeSink,
    /// Per-`(actor, synthetic_item_id)` count already reserved this tick.
    synthetic_spent: BTreeMap<(u32, u32), u16>,
}

impl<'a> EcsHost<'a> {
    fn new<'w>(
        now: u64,
        tick: u64,
        paused: bool,
        snap: &'a EcsSnapshot,
        read: &'a ClassicReadResources<'w>,
        write: &'a mut ClassicWriteResources<'w>,
        use_pazaak_busy: bool,
    ) -> Self {
        Self {
            now,
            tick,
            paused,
            mod_index: u32::from(MOD_INDEX),
            snap,
            level: &read.level,
            book: &read.book.0,
            party_leader: read.party_leader.0,
            reputation: &read.reputation.0,
            seats_held: read.seats_held.0,
            mod_settings: &read.mod_settings,
            mod_weapon_sets: &read.mod_weapon_sets,
            components: &mut write.components,
            mod_kv: &mut write.mod_kv,
            hits: &mut write.hits,
            combat_log: &mut write.combat_log,
            floating_feedback: &mut write.floating_feedback,
            pending_feedback: &mut write.pending_feedback,
            exchange_buffer: &mut write.exchange_buffer,
            active_exchanges: &mut write.active_exchanges,
            nav_goals: &mut write.nav_goals,
            facing_goals: &mut write.facing_goals,
            party: &mut write.party,
            mod_pause: &mut write.mod_pause,
            notices: &mut write.notices,
            next_effect: &mut write.next_effect,
            step_view: &mut write.step_view,
            script_queue: &mut write.script_queue,
            caller_seat: None,
            use_pazaak_busy,
            combatants: OnceCell::new(),
            deferred_muts: Vec::new(),
            notice_sink: ModNoticeSink::new(),
            synthetic_spent: BTreeMap::new(),
        }
    }

    pub(crate) fn set_caller_seat(&mut self, seat: Option<Seat>) {
        self.caller_seat = seat;
    }

    pub(crate) fn finish(mut self) -> Vec<DeferredActorMut> {
        let emitted = self.notice_sink.drain();
        if !emitted.is_empty() {
            for (seat, notice) in emitted {
                self.notices.0.push((seat, Notice::Mod(notice)));
            }
        }
        self.deferred_muts
    }

    fn standing(&self) -> Option<Standing<'_>> {
        self.level.repute.as_ref().map(|r| r.with(self.reputation))
    }

    fn relation_between(&self, a: &ActorSnap, b: &ActorSnap) -> Relation {
        module_relation(self.standing(), a.side, b.side)
    }

    fn party_anchor(&self) -> Option<&ActorSnap> {
        self.snap
            .actors
            .values()
            .find(|a| a.avatar == Some(LEADER_SEAT) && !a.is_object)
            .or_else(|| self.snap.actors.values().find(|a| a.in_party))
    }

    fn compute_combatants(&self) -> Vec<CombatantEntry> {
        let mut out = Vec::with_capacity(self.snap.actors.len());
        let anchor = self.party_anchor();
        let lent = self.party_leader;
        let avatars = self.snap.actors.values().map(|a| (a.id, a.avatar));
        for snap in self.snap.actors.values() {
            if self.use_pazaak_busy && self.step_view.pazaak_busy.contains(&snap.id.0) {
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
            if seat_of(snap.id, avatars.clone(), lent).is_some() {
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

    fn actor_cc_flags(&self, fighter: &Fighter) -> u32 {
        use sim_world::combat::force::Hold;
        let mut bits = 0u32;
        if fighter.force.stunned(self.now) {
            match fighter.force.hold {
                Hold::Stun | Hold::DroidStun | Hold::Ears => bits |= cc_flags::STUNNED,
                Hold::Fear => bits |= cc_flags::FEAR,
                Hold::Paralyze => bits |= cc_flags::PARALYZED,
                Hold::Sleep => bits |= cc_flags::SLEEP,
                Hold::Choke => bits |= cc_flags::CHOKE,
                Hold::Whirlwind => bits |= cc_flags::WHIRLWIND,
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
        let book = self.book;
        if !snap.in_party
            && let Some(set) = snap
                .facts
                .as_deref()
                .and_then(|facts| self.level.balance(facts.multiplier_set))
        {
            let spawn_level = match snap.fighter.spawn_player_level {
                0 => self.step_view.pc_level,
                lvl => i32::from(lvl),
            };
            weapon = set.weapon_with_rules(weapon, spawn_level, book);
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
            Delivery::Blaster(Blaster::Ion | Blaster::Disruptor | Blaster::Sonic)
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
            targeting_rank: passive::targeting_with_rules(&sheet.feats, &weapon, book)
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

    /// Reserves one use of `item_id` for `actor` within this tick's inventory
    /// view so two party members cannot throw the last shared grenade in the
    /// same tick.
    fn reserve_consumable(&mut self, actor: u32, item_id: u32, spell_row: u16) -> Result<(), i32> {
        let Some(snap) = self.snap.actors.get(&actor) else {
            return Err(SIM_ERR_NOT_FOUND);
        };
        if !snap.fighter.alive() {
            return Err(SIM_ERR_NOT_FOUND);
        }
        let synthetic = item_id == 0 || (item_id & 0x8000_0000) != 0;
        if !synthetic {
            if snap.in_party
                && let Some(entry) = self
                    .write
                    .step_view
                    .party_consumables
                    .iter_mut()
                    .find(|e| e.item_id == item_id)
            {
                if entry.stack_count == 0 {
                    return Err(SIM_ERR_NOT_FOUND);
                }
                if entry.stack_count < u16::MAX {
                    entry.stack_count -= 1;
                }
                return Ok(());
            }
            if let Some(entries) = self.step_view.actor_consumables.get_mut(&actor)
                && let Some(entry) = entries.iter_mut().find(|e| e.item_id == item_id)
            {
                if entry.stack_count == 0 {
                    return Err(SIM_ERR_NOT_FOUND);
                }
                if entry.stack_count < u16::MAX {
                    entry.stack_count -= 1;
                }
                return Ok(());
            }
            return Err(SIM_ERR_NOT_FOUND);
        }
        if item_id == 0 {
            if spell_row == 0 {
                return Err(SIM_ERR_NOT_FOUND);
            }
            return Ok(());
        }
        let slot = (item_id & !0x8000_0000) as usize;
        let Some(carried) = snap.effective.items.get(slot).and_then(|c| *c) else {
            return Err(SIM_ERR_NOT_FOUND);
        };
        let spent = self.synthetic_spent.entry((actor, item_id)).or_insert(0);
        if *spent >= u16::from(carried.count) {
            return Err(SIM_ERR_NOT_FOUND);
        }
        *spent += 1;
        Ok(())
    }

    pub(crate) fn is_paused(&self) -> bool {
        self.paused
    }

    pub(crate) fn may_command(&self, actor: u32) -> bool {
        let Some(caller) = self.caller_seat else {
            return false;
        };
        let Some(target) = self.snap.actors.get(&actor) else {
            return false;
        };
        let avatars = self.snap.actors.values().map(|a| (a.id, a.avatar));
        let lent = self.party_leader;
        if body_of(caller, avatars.clone(), lent) == Some(SimId(actor)) {
            return true;
        }
        caller == LEADER_SEAT && target.in_party && seat_of(SimId(actor), avatars, lent).is_none()
    }

    pub(crate) fn combatants(&self) -> &[CombatantEntry] {
        self.combatants.get_or_init(|| self.compute_combatants())
    }

    pub(crate) fn actor_summary(&self, entity_id: u32) -> Option<SimActorSummary> {
        let Some(snap) = self.snap.actors.get(&entity_id) else {
            let obj = self.snap.objects.get(&entity_id)?;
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
            if self.step_view.party_restrict {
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
        if self.step_view.party_solo {
            af |= actor_flags::SOLO;
        }
        if f.pack
            .shield
            .is_some_and(|s| s.until > self.now && s.left > 0)
        {
            af |= actor_flags::SHIELD_ACTIVE;
        }
        let lent = self.party_leader;
        let avatars = self.snap.actors.values().map(|a| (a.id, a.avatar));
        let driver_seat = seat_of(snap.id, avatars, lent).map_or(u8::MAX, |seat| seat.0);
        if self.step_view.talking_actors.contains(&entity_id) {
            af |= actor_flags::IN_CONVERSATION;
        }
        let main = sheet.main_weapon();
        let off = sheet.weapons[1];
        let queue_len = self
            .write
            .step_view
            .script_heads
            .get(&entity_id)
            .map_or(0, |head| head.queue_len);
        let npc_ai_style = self
            .write
            .step_view
            .ai_styles
            .get(&entity_id)
            .copied()
            .unwrap_or(0);
        let weapon_set_active = self
            .read
            .mod_weapon_sets
            .0
            .get(&entity_id)
            .copied()
            .unwrap_or(0);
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

    pub(crate) fn combat_sheet(&self, entity_id: u32) -> Option<CombatSheetView> {
        let game = self.level.game;
        let book = self.book;
        let Some(snap) = self.snap.actors.get(&entity_id) else {
            let _obj = self.snap.objects.get(&entity_id)?;
            return Some(CombatSheetView {
                classes: [u8::MAX; 3],
                level_total: 1,
                size: CREATURE_SIZE_MEDIUM,
                armor_dex_cap: u8::MAX,
                sheet_flags: if game == Game::Tsl {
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
            .defence_with_rules(book)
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
        if let Some(career) = self.step_view.careers.get(&entity_id) {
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
        if passive::finesse(&sheet.feats, &sheet.main_weapon(), game) {
            sf |= sheet_flags::WEAPON_FINESSE_VALID;
        }
        if game == Game::Tsl {
            sf |= sheet_flags::TSL;
        }
        if shield.is_some_and(|s| s.endless) {
            sf |= sheet_flags::SHIELD_ENDLESS;
        }
        if sheet.flags & sheet_fl::MIGHTY != 0 {
            sf |= sheet_flags::MIGHTY;
        }

        let mut threatened_by = 0u8;
        let mut flanking_allies = 0u8;
        for other in self.snap.actors.values() {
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
            && let Some(target) = self.snap.actors.get(&target_id.0)
        {
            for other in self.snap.actors.values() {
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

        let caps = gear::Caps::of_with_rules(sheet, book);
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
        let extra_atk = i32::from(sheet.attack) - (atk_pos - atk_neg);
        if extra_atk >= 0 {
            atk_pos = atk_pos.saturating_add(extra_atk);
        } else {
            atk_neg = atk_neg.saturating_add(-extra_atk);
        }
        let damage_effect_mod = (dmg_pos.min(caps.damage.0) - dmg_neg.min(caps.damage.1))
            .clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
        let fr_cap = book.force.rolls.resistance_most;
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
        let fr_base = sim_force::resistance_with_rules(
            sheet.level,
            f.force.absorbing(self.now),
            fr_inc.max(i32::from(sheet.gear.force_resist)),
            book,
        );
        let force_resistance = (fr_base - fr_dec).clamp(0, i32::from(u16::MAX)) as u16;
        let base_force_dc = sim_force::save_dc_with_rules(sheet, book) as i16 as u16;

        let is_pc = sheet.flags & sheet_fl::PLAYER_CHARACTER != 0
            || (snap.avatar == Some(LEADER_SEAT) && !snap.is_object);
        let pc_cha_mod: i8 = if game == Game::Tsl && snap.in_party && !is_pc {
            self.snap
                .actors
                .values()
                .find(|a| {
                    a.effective.flags & sheet_fl::PLAYER_CHARACTER != 0
                        || (a.avatar == Some(LEADER_SEAT) && !a.is_object)
                })
                .map_or(0, |pc| {
                    pc.effective
                        .modifier(Ability::Charisma)
                        .clamp(i32::from(i8::MIN), i32::from(i8::MAX)) as i8
                })
        } else {
            0
        };

        let (mut crush_tier, mut inspire_tier) = (0u32, 0u32);
        if game == Game::Tsl && snap.in_party {
            let align = &book.items.alignment;
            for mate in self.snap.actors.values() {
                if !mate.in_party || !mate.fighter.alive() {
                    continue;
                }
                let powers = &mate.effective.powers;
                let ge = mate.worn.good_evil;
                if ge <= align.dark_most {
                    if powers.has(rules::rows::spells::FORCE_POWER_CRUSH_OPPOSITION_VI) {
                        crush_tier = crush_tier.max(2);
                    } else if powers.has(rules::rows::spells::FORCE_POWER_CRUSH_OPPOSITION_III) {
                        crush_tier = crush_tier.max(1);
                    }
                }
                if ge >= align.light_least {
                    if powers.has(rules::rows::spells::FORCE_POWER_INSPIRE_FOLLOWERS_VI) {
                        inspire_tier = inspire_tier.max(2);
                    } else if powers.has(rules::rows::spells::FORCE_POWER_INSPIRE_FOLLOWERS_III) {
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

    pub(crate) fn has_feat(&self, entity_id: u32, feat_row: u16) -> Option<bool> {
        Some(self.snap.actors.get(&entity_id)?.effective.knows(feat_row))
    }

    pub(crate) fn has_power(&self, entity_id: u32, spell_row: u16) -> Option<bool> {
        Some(
            self.snap
                .actors
                .get(&entity_id)?
                .effective
                .powers
                .has(spell_row),
        )
    }

    pub(crate) fn consumables(
        &self,
        entity_id: u32,
        kind_filter: u8,
        out: &mut Vec<ConsumableEntry>,
    ) {
        out.clear();
        let Some(snap) = self.snap.actors.get(&entity_id) else {
            return;
        };
        if self.step_view.has_script_library {
            let mut entries = Vec::new();
            let mut saw_kind_in_bag = false;
            if snap.in_party {
                for &entry in &self.step_view.party_consumables {
                    if kind_filter == consumable_kind::ALL || entry.kind == kind_filter {
                        saw_kind_in_bag = true;
                        if entry.stack_count > 0 {
                            entries.push(entry);
                        }
                    }
                }
            }
            if let Some(actor_items) = self.step_view.actor_consumables.get(&entity_id) {
                for &entry in actor_items {
                    if kind_filter == consumable_kind::ALL || entry.kind == kind_filter {
                        saw_kind_in_bag = true;
                        if entry.stack_count > 0 {
                            entries.push(entry);
                        }
                    }
                }
            }
            if saw_kind_in_bag {
                entries.sort_by_key(|e| e.item_id);
                out.extend(entries);
                return;
            }
        }
        for (slot, carried) in snap.effective.items.iter().enumerate() {
            let Some(carried) = carried else {
                continue;
            };
            let item_id = 0x8000_0000 | (slot as u32);
            let spent = self
                .synthetic_spent
                .get(&(entity_id, item_id))
                .copied()
                .unwrap_or(0);
            let remaining = u16::from(carried.count).saturating_sub(spent);
            if remaining == 0 {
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
                item_id,
                label_hash: u32::from(carried.row),
                spell_row: carried.row,
                base_item: 0,
                stack_count: remaining,
                kind,
                dc: 0,
            });
        }
    }

    pub(crate) fn relation(&self, a: u32, b: u32) -> Option<i32> {
        let sa = self.snap.actors.get(&a)?;
        if let Some(sb) = self.snap.actors.get(&b) {
            let code = match self.relation_between(sa, sb) {
                Relation::Itself => relation::ITSELF,
                Relation::Party => relation::PARTY,
                Relation::Hostile => relation::HOSTILE,
                Relation::Outsider { .. } => relation::OUTSIDER,
            };
            return Some(code);
        }
        let obj = self.snap.objects.get(&b)?;
        Some(if obj.attackable {
            relation::HOSTILE
        } else {
            relation::OUTSIDER
        })
    }

    pub(crate) fn has_los(&self, a: u32, b: u32) -> Option<bool> {
        let sa = self.snap.actors.get(&a)?;
        let door_states = self.snap.door_states.as_deref();
        if let Some(sb) = self.snap.actors.get(&b) {
            if sa.id == sb.id {
                return Some(true);
            }
            return Some(self.level.sees(door_states, sa.eye_units, sb.chest_units));
        }
        let obj = self.snap.objects.get(&b)?;
        let from_m = math::scale(sa.eye_units, UNIT);
        let sees_pt = |pt: [f32; 3]| {
            let tr = self.level.line(door_states, from_m, pt);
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

    pub(crate) fn has_seen(&self, observer: u32, other: u32) -> Option<bool> {
        if observer == other {
            return Some(true);
        }
        Some(
            self.write
                .step_view
                .perceived_seen
                .get(&observer)
                .is_some_and(|seen| seen.contains(&other)),
        )
    }

    pub(crate) fn distance_m(&self, a: u32, b: u32) -> Option<f32> {
        let sa = self.snap.actors.get(&a)?;
        if let Some(sb) = self.snap.actors.get(&b) {
            return Some(math::length(math::sub(sb.pos_m, sa.pos_m)));
        }
        let obj = self.snap.objects.get(&b)?;
        let d_center = math::length(math::sub(obj.pos_m, sa.pos_m));
        let d_use = obj
            .facts
            .nearest_use_point(sa.pos_m)
            .map_or(d_center, |pt| math::length(math::sub(pt, sa.pos_m)));
        Some(d_center.min(d_use))
    }

    pub(crate) fn round_anim(
        &self,
        attacker: u32,
        target: u32,
        feat_row: u16,
        answer: u8,
        variant_seed: u8,
    ) -> Option<RoundAnimResult> {
        let sa = self.snap.actors.get(&attacker)?;
        let is_object_target =
            !self.snap.actors.contains_key(&target) && self.snap.objects.contains_key(&target);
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
            let sb = self.snap.actors.get(&target).unwrap_or(sa);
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
        let (swing_row, answer_row, hit_ms) = if let Some(table) = self.level.rounds.as_deref() {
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

    pub(crate) fn script_queue_head(&self, entity_id: u32) -> Option<ScriptQueueHead> {
        if !self.snap.actors.contains_key(&entity_id) {
            return None;
        }
        Some(
            self.write
                .step_view
                .script_heads
                .get(&entity_id)
                .copied()
                .unwrap_or_default(),
        )
    }

    pub(crate) fn read_component_bytes(
        &self,
        entity_id: u32,
        comp_index: u16,
    ) -> Result<Option<&[u8]>, i32> {
        let Some(table_idx) = self
            .write
            .components
            .descriptors()
            .iter()
            .position(|d| d.mod_index == self.mod_index && d.local_index == comp_index)
        else {
            return Err(SIM_ERR_PERMISSION);
        };
        Ok(self.components.get(table_idx, SimId(entity_id)))
    }

    pub(crate) fn write_component_bytes(
        &mut self,
        entity_id: u32,
        comp_index: u16,
        bytes: Option<&[u8]>,
    ) -> Result<(), i32> {
        let Some(table_idx) = self
            .write
            .components
            .descriptors()
            .iter()
            .position(|d| d.mod_index == self.mod_index && d.local_index == comp_index)
        else {
            return Err(SIM_ERR_PERMISSION);
        };
        if !self.snap.actors.contains_key(&entity_id) {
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
        self.write
            .components
            .set(table_idx, SimId(entity_id), bytes.to_vec());
        Ok(())
    }

    pub(crate) fn rng_next_u32(&mut self) -> u32 {
        let ns = self
            .read
            .mod_settings
            .mod_id_for(self.mod_index)
            .unwrap_or(MOD_ID);
        self.mod_kv.next_rng_u32(ns)
    }

    pub(crate) fn setting(&self, key: &str) -> Option<&SimSettingValue> {
        self.mod_settings.get(self.mod_index, key)
    }

    pub(crate) fn emit(&mut self, cmd: ValidatedSimCmd) -> Result<(), i32> {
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
        let seat_count = self.seats_held;
        let mod_index = self.mod_index;
        let now = self.now;
        match cmd {
            ValidatedSimCmd::DealCombatBlow(c) => self.exec_deal_combat_blow(c),
            ValidatedSimCmd::PlayCombatExchange(c) => self.exec_play_combat_exchange(c),
            ValidatedSimCmd::StartCastPower(c) => {
                self.script_queue.mod_index = mod_index;
                self.write
                    .script_queue
                    .cmds
                    .push(ClassicScriptCmd::StartCastPower(c));
            }
            ValidatedSimCmd::UseConsumable(c) => {
                let free = c.flags & consumable_flags::FREE_ACTION != 0;
                if !free {
                    // Best-effort reservation in this tick's view; `exec_use_consumable`
                    // still performs the authoritative inventory deduction.
                    let _ = self.reserve_consumable(c.actor, c.item_id, c.spell_row);
                }
                self.queue_consumable_facing(c.actor, c.target);
                self.script_queue.mod_index = mod_index;
                self.write
                    .script_queue
                    .cmds
                    .push(ClassicScriptCmd::UseConsumable(c));
            }
            ValidatedSimCmd::LayMine(c) => {
                self.script_queue.mod_index = mod_index;
                self.write
                    .script_queue
                    .cmds
                    .push(ClassicScriptCmd::LayMine(c));
            }
            ValidatedSimCmd::SetNavGoal(c) => self.exec_set_nav_goal(c),
            ValidatedSimCmd::CancelNavGoal(c) => {
                self.nav_goals.0.remove(&c.actor);
                self.facing_goals.0.remove(&c.actor);
                if let Some(snap) = self.snap.actors.get(&c.actor) {
                    self.deferred_muts
                        .push(DeferredActorMut::ClearWalker(snap.entity));
                }
            }
            ValidatedSimCmd::ForceLeap(c) => {
                self.script_queue.mod_index = mod_index;
                self.write
                    .script_queue
                    .cmds
                    .push(ClassicScriptCmd::ForceLeap(c));
            }
            ValidatedSimCmd::AdvanceScriptAction(c) => {
                self.script_queue.mod_index = mod_index;
                self.write
                    .script_queue
                    .cmds
                    .push(ClassicScriptCmd::AdvanceScriptAction(c));
            }
            ValidatedSimCmd::FireScriptEvent(c) => {
                self.script_queue.mod_index = mod_index;
                self.write
                    .script_queue
                    .cmds
                    .push(ClassicScriptCmd::FireScriptEvent(c));
            }
            ValidatedSimCmd::SetFighterTarget(c) => {
                if let Some(snap) = self.snap.actors.get(&c.actor) {
                    let target = if c.target == NO_ID {
                        Some(None)
                    } else if self.snap.all_ids.contains(&c.target) {
                        Some(Some(SimId(c.target)))
                    } else {
                        None
                    };
                    if let Some(target) = target {
                        self.deferred_muts.push(DeferredActorMut::SetTarget {
                            entity: snap.entity,
                            target,
                        });
                    }
                }
            }
            ValidatedSimCmd::SetCombatUntil(c) => {
                if let Some(snap) = self.snap.actors.get(&c.actor) {
                    let clamped = c.until_ms.min(now.saturating_add(MAX_TEMP_MOD_DURATION_MS));
                    self.deferred_muts.push(DeferredActorMut::SetCombatUntil {
                        entity: snap.entity,
                        until_ms: clamped,
                        ready: clamped > now,
                    });
                }
            }
            ValidatedSimCmd::SwitchWeaponSet(c) => {
                self.script_queue.mod_index = mod_index;
                self.write
                    .script_queue
                    .cmds
                    .push(ClassicScriptCmd::SwitchWeaponSet(c));
            }
            ValidatedSimCmd::ApplyTempRoundMod(c) => self.exec_apply_temp_round_mod(c),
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
                push_capped(&mut self.combat_log.0, entry, MAX_BUFFERED_MOD_RECORDS);
                let mut payload = Vec::with_capacity(40);
                payload.extend_from_slice(&c.category.to_le_bytes());
                payload.extend_from_slice(&c.actor.to_le_bytes());
                payload.extend_from_slice(&c.target.to_le_bytes());
                payload.extend_from_slice(&c.strref_or_key.to_le_bytes());
                for arg in c.args {
                    payload.extend_from_slice(&arg.to_le_bytes());
                }
                self.notice_sink.push(
                    None,
                    mod_index.min(u32::from(u16::MAX)) as u16,
                    MOD_NOTICE_TAG_COMBAT_LOG,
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
                    &mut self.floating_feedback.0,
                    entry,
                    MAX_BUFFERED_MOD_RECORDS,
                );
                if c.strref_or_key != 0 {
                    self.pending_feedback.0.push(Feedback {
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
                self.notice_sink.push(
                    None,
                    mod_index.min(u32::from(u16::MAX)) as u16,
                    MOD_NOTICE_TAG_FLOATING_FEEDBACK,
                    payload,
                    seat_count,
                );
            }
            ValidatedSimCmd::RequestPause(c) => self.exec_request_pause(c, seat_count),
            ValidatedSimCmd::EmitModNotice { header, payload } => {
                let seat = if header.seat == u8::MAX {
                    None
                } else {
                    Some(Seat(header.seat))
                };
                self.notice_sink.push(
                    seat,
                    mod_index.min(u32::from(u16::MAX)) as u16,
                    header.tag,
                    payload,
                    seat_count,
                );
            }
        }
        Ok(())
    }

    pub(crate) fn start_grenade_throw(
        &mut self,
        actor: u32,
        target: u32,
        item_id: u32,
        spell_row: u16,
        release_ms: u16,
    ) -> Result<(), i32> {
        if self.paused {
            return Err(SIM_ERR_PAUSED_FORBIDDEN);
        }
        self.reserve_consumable(actor, item_id, spell_row)?;
        if let Some(snap) = self.snap.actors.get(&actor) {
            self.deferred_muts
                .push(DeferredActorMut::ExtendCombatUntil {
                    entity: snap.entity,
                    until_ms: self.now + COMBAT_MS,
                });
        }
        self.queue_consumable_facing(actor, target);
        self.script_queue.mod_index = self.mod_index;
        self.write
            .script_queue
            .cmds
            .push(ClassicScriptCmd::StartGrenadeThrow {
                actor,
                target,
                item_id,
                spell_row,
                release_ms,
            });
        Ok(())
    }

    pub(crate) fn lob_grenade(
        &mut self,
        actor: u32,
        target: u32,
        target_pos_m: [f32; 3],
        spell_row: u16,
    ) -> Result<(), i32> {
        if self.paused {
            return Err(SIM_ERR_PAUSED_FORBIDDEN);
        }
        self.script_queue.mod_index = self.mod_index;
        self.write
            .script_queue
            .cmds
            .push(ClassicScriptCmd::LobGrenade {
                actor,
                target,
                target_pos_m,
                spell_row,
            });
        Ok(())
    }

    fn queue_consumable_facing(&mut self, actor: u32, target: u32) {
        let target_id = if target == NO_ID { actor } else { target };
        if target_id == actor {
            return;
        }
        if let (Some(att), Some(tgt)) = (
            self.snap.actors.get(&actor),
            self.snap.actors.get(&target_id),
        ) && att.has_player
            && tgt.has_player
        {
            self.deferred_muts.push(DeferredActorMut::FaceTarget {
                actor: att.entity,
                target_pos: tgt.origin_units,
            });
        }
    }

    fn exec_deal_combat_blow(&mut self, c: SimCmdDealCombatBlow) {
        let Some(att) = self.snap.actors.get(&c.attacker) else {
            return;
        };
        if !att.fighter.alive() {
            return;
        }
        let (is_object_target, tgt_point, tgt_origin) =
            if let Some(tgt) = self.snap.actors.get(&c.target) {
                if !tgt.fighter.alive() {
                    return;
                }
                self.deferred_muts
                    .push(DeferredActorMut::ReadyWeapon(att.entity));
                self.deferred_muts
                    .push(DeferredActorMut::ReadyWeapon(tgt.entity));
                (
                    false,
                    tgt.has_player.then_some(tgt.chest_units),
                    tgt.has_player.then_some(tgt.origin_units),
                )
            } else if self.snap.objects.contains_key(&c.target) {
                self.deferred_muts
                    .push(DeferredActorMut::ReadyWeapon(att.entity));
                (true, None, None)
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
        let damage_type = if c.damage_type == mod_abi::sim_v7::UNTYPED
            || usize::from(c.damage_type) >= DAMAGE_TYPES
        {
            None
        } else {
            Some(c.damage_type)
        };
        let direction = att
            .has_player
            .then_some(att.origin_units)
            .zip(tgt_origin)
            .map(|(a, b)| {
                let mut d = math::sub(b, a);
                let _ = math::normalize(&mut d);
                d
            });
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
        self.hits.0.push(Hit {
            attacker: SimId(c.attacker),
            target: SimId(c.target),
            source: Source::PreResolved(pre),
            point: tgt_point,
            direction,
        });
    }

    fn exec_play_combat_exchange(&mut self, c: SimCmdPlayCombatExchange) {
        let Some(att) = self.snap.actors.get(&c.attacker) else {
            return;
        };
        let duration_ms = if c.duration_ms == 0 {
            DEFAULT_EXCHANGE_DURATION_MS
        } else {
            u32::from(c.duration_ms).min(MAX_EXCHANGE_DURATION_MS)
        };
        let entry = ModCombatExchangeEntry {
            mod_index: self.mod_index.min(u32::from(u16::MAX)) as u16,
            at_ms: self.now,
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
        push_capped(&mut self.exchange_buffer.0, entry, MAX_BUFFERED_MOD_RECORDS);

        let attacker_grip = WeaponGripStyle::from_sheet(&att.effective, att.creature_model);
        let (target_meta, target_pos, defender_grip) = if c.target == NO_ID {
            (None, None, WeaponGripStyle::Unarmed)
        } else if let Some(tgt) = self.snap.actors.get(&c.target) {
            (
                Some((tgt.entity, true)),
                tgt.has_player.then_some(tgt.origin_units),
                WeaponGripStyle::from_sheet(&tgt.effective, tgt.creature_model),
            )
        } else if let Some(obj) = self.snap.objects.get(&c.target) {
            (
                None,
                Some(math::scale(obj.facts.position, 1.0 / UNIT)),
                WeaponGripStyle::Creature,
            )
        } else {
            (None, None, WeaponGripStyle::Unarmed)
        };

        let kind = classify_exchange_kind(
            &c,
            attacker_grip,
            defender_grip,
            self.level.rounds.as_deref(),
        );
        let mut flags = c.flags;
        if kind == CombatExchangeKind::BlasterDeflect {
            flags |= EXCHANGE_FLAG_DEFLECTED;
        }
        let replicated = CombatExchange {
            exchange_id: 0,
            kind,
            attacker: SimId(c.attacker),
            defender: opt_sim_id(c.target),
            swing_row: c.swing_row,
            answer_row: c.answer_row,
            attacker_grip,
            defender_grip,
            start_tick: self.tick,
            start_ms: self.now,
            hit_ms: c.hit_ms,
            duration_ms: duration_ms.min(u32::from(u16::MAX)) as u16,
            flags,
            bolt_style: c.bolt_style,
            bolt_color: c.bolt_color,
        };

        if self.script_queue.is_empty() {
            self.active_exchanges.push(replicated);
            self.deferred_muts
                .push(DeferredActorMut::PlayExchangeVisual {
                    attacker: att.entity,
                    target: target_meta,
                    target_pos,
                    cmd: c,
                });
        } else {
            self.write
                .script_queue
                .cmds
                .push(ClassicScriptCmd::ApplyExchangeVisual {
                    mod_index: self.mod_index,
                    cmd: c,
                });
            self.write
                .script_queue
                .cmds
                .push(ClassicScriptCmd::PushExchange(replicated));
        }
    }

    fn exec_set_nav_goal(&mut self, c: SimCmdSetNavGoal) {
        let Some(att) = self.snap.actors.get(&c.actor) else {
            return;
        };
        if !att.fighter.alive() {
            return;
        }
        let mut is_door_object = false;
        let mut is_object_target = false;
        let point = if c.flags & nav_flags::USE_TARGET_ENTITY != 0 && c.target != NO_ID {
            if let Some(tgt) = self.snap.actors.get(&c.target) {
                if !tgt.has_player {
                    return;
                }
                tgt.origin_units
            } else if let Some(obj) = self.snap.objects.get(&c.target) {
                is_object_target = true;
                is_door_object = obj.facts.kind == ObjectKind::Door;
                let goal_m = obj
                    .facts
                    .nearest_use_point(att.pos_m)
                    .unwrap_or(obj.facts.position);
                math::scale(goal_m, 1.0 / UNIT)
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
        if is_door_object && range_m <= 2.5 {
            range_m = range_m.min(0.8);
        }
        let range = range_m / UNIT;
        let run = c.flags & nav_flags::RUN != 0;
        let target =
            (c.flags & nav_flags::USE_TARGET_ENTITY != 0 && c.target != NO_ID && !is_object_target)
                .then_some(SimId(c.target));
        let face_target = c.flags & nav_flags::FACE_TARGET != 0 || is_object_target;
        let owner_mod = self.mod_index.min(u32::from(u16::MAX)) as u16;
        self.facing_goals.0.remove(&c.actor);
        self.nav_goals.0.insert(
            c.actor,
            NavGoalEntry {
                goal: Goal { point, range, run },
                target,
                face_target,
                owner_mod,
            },
        );
    }

    fn exec_apply_temp_round_mod(&mut self, c: SimCmdApplyTempRoundMod) {
        if !self.script_queue.is_empty() {
            self.write
                .script_queue
                .cmds
                .push(ClassicScriptCmd::ApplyTempRoundMod {
                    mod_index: self.mod_index,
                    cmd: c,
                });
            return;
        }
        let Some(snap) = self.snap.actors.get(&c.actor) else {
            return;
        };
        if !snap.fighter.alive() {
            return;
        }
        let until = if c.flags & temp_mod_flags::DURATION_MS != 0 {
            if c.expires_ms == 0 {
                return;
            }
            self.now
                .saturating_add(c.expires_ms.min(MAX_TEMP_MOD_DURATION_MS))
        } else {
            if c.expires_ms <= self.now {
                return;
            }
            c.expires_ms
                .min(self.now.saturating_add(MAX_TEMP_MOD_DURATION_MS))
        };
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
        let first_id = self.next_effect.0;
        self.next_effect.0 = first_id.wrapping_add(changes.len() as u32);
        self.deferred_muts
            .push(DeferredActorMut::ApplyTempRoundMod {
                entity: snap.entity,
                first_id,
                until,
                changes,
                shield_delta: c.shield_delta,
                flags: c.flags,
                actor_id: c.actor,
            });
    }

    fn exec_request_pause(&mut self, c: SimCmdRequestPause, seat_count: u8) {
        if c.flags & (pause_flags::RESUME | pause_flags::FORCE) != 0 {
            return;
        }
        let seat = LEADER_SEAT;
        let should_set = self.party.paused_by.is_none();
        if should_set {
            self.party.paused_by = Some(seat);
            self.mod_pause.owner_mod = Some(self.mod_index);
            self.mod_pause.reason_tag = Some(c.reason_tag);
            let mut payload = Vec::with_capacity(4);
            payload.extend_from_slice(&c.reason_tag.to_le_bytes());
            payload.push(seat.0);
            payload.push(0);
            self.notice_sink.push(
                None,
                self.mod_index.min(u32::from(u16::MAX)) as u16,
                MOD_NOTICE_TAG_PAUSE_REASON,
                payload,
                seat_count,
            );
        }
    }
}

/// Runs Classic's mode-activation setup inside `Stage::ModModeSwitch`.
fn on_mode_change_system(
    mut entities: WorldEntityQuery<'_, '_>,
    read: ClassicReadResources<'_>,
    mut write: ClassicWriteResources<'_>,
) {
    if !write.step_view.populated {
        return;
    }
    let has_classic_activation = read
        .modes
        .transitions
        .iter()
        .any(|t| t.mod_index == MOD_INDEX && t.is_active);
    if !has_classic_activation {
        return;
    }
    let now = read.clock.time_ms;
    let tick = read.clock.tick;
    let paused = write.party.paused_by.is_some();
    let game_byte = match read.level.game {
        Game::K1 => 0,
        Game::Tsl => 1,
    };
    let rules = Rules::from_rule_book(&read.book.0);
    let snap = EcsSnapshot::from_query(&entities, &read, now);
    let transitions: Vec<_> = read
        .modes
        .transitions
        .iter()
        .copied()
        .filter(|t| t.mod_index == MOD_INDEX && t.is_active)
        .collect();
    let ecs_host = EcsHost::new(now, tick, paused, &snap, &read, &mut write, false);
    let mut host = Host::from_ecs(ecs_host, rules);
    for t in transitions {
        let mut flags = 0u32;
        if t.is_initial {
            flags |= mode_change_flags::INITIAL;
        }
        if paused {
            flags |= mode_change_flags::PAUSED;
        }
        let ctx = ModeChangeCtx {
            now_ms: now,
            tick,
            mod_index: t.mod_index,
            is_active: 1,
            game: game_byte,
            flags,
        };
        on_mode_change(&mut host, &ctx);
    }
    let muts = host.finish_ecs();
    apply_deferred_muts(&mut entities, muts, now, u32::from(MOD_INDEX));
}

/// Runs Classic's pause-safe actions inside `Stage::ModPausedActions`.
fn paused_actions_system(
    mut entities: WorldEntityQuery<'_, '_>,
    read: ClassicReadResources<'_>,
    mut write: ClassicWriteResources<'_>,
) {
    if !write.step_view.populated {
        return;
    }
    let classic_actions: Vec<ClassicInputAction> = write
        .step_view
        .actions
        .iter()
        .filter(|a| match a {
            ClassicInputAction::Mod(m) => m.mod_index == MOD_INDEX && m.passes_break,
            ClassicInputAction::UseItem(u) => u.mod_index == MOD_INDEX,
        })
        .cloned()
        .collect();
    if classic_actions.is_empty() {
        return;
    }
    let now = read.clock.time_ms;
    let tick = read.clock.tick;
    let rules = Rules::from_rule_book(&read.book.0);
    let snap = EcsSnapshot::from_query(&entities, &read, now);
    let ecs_host = EcsHost::new(now, tick, true, &snap, &read, &mut write, false);
    let mut host = Host::from_ecs(ecs_host, rules);
    run_staged_actions(&mut host, &snap, &read, &classic_actions, now, true);
    let muts = host.finish_ecs();
    apply_deferred_muts(&mut entities, muts, now, u32::from(MOD_INDEX));
}

/// Runs Classic's live actions and combat round step inside `Stage::ModCombat`.
fn mod_combat_system(
    mut entities: WorldEntityQuery<'_, '_>,
    read: ClassicReadResources<'_>,
    mut write: ClassicWriteResources<'_>,
) {
    if !write.step_view.populated {
        return;
    }
    let classic_actions: Vec<ClassicInputAction> = write
        .step_view
        .actions
        .iter()
        .filter(|a| match a {
            ClassicInputAction::Mod(m) => m.mod_index == MOD_INDEX,
            ClassicInputAction::UseItem(u) => u.mod_index == MOD_INDEX,
        })
        .cloned()
        .collect();
    let run_tick = write
        .step_view
        .active_builtin_combat_modes
        .contains(&MOD_INDEX)
        && !read.scene_held.world
        && !write.step_view.in_minigame
        && !write.step_view.all_seats_in_pazaak;

    if classic_actions.is_empty() && !run_tick {
        return;
    }

    let now = read.clock.time_ms;
    let tick = read.clock.tick;
    let dt_ms = read.clock.msec;
    let rules = Rules::from_rule_book(&read.book.0);

    let mut snap = EcsSnapshot::from_query(&entities, &read, now);

    // 1. Live actions (and combat `UseItem` forwarded to Classic).
    if !classic_actions.is_empty() {
        let ecs_host = EcsHost::new(now, tick, false, &snap, &read, &mut write, false);
        let mut host = Host::from_ecs(ecs_host, rules);
        run_staged_actions(&mut host, &snap, &read, &classic_actions, now, false);
        let muts = host.finish_ecs();
        apply_deferred_muts(&mut entities, muts, now, u32::from(MOD_INDEX));
        if run_tick {
            snap = EcsSnapshot::from_query(&entities, &read, now);
        }
    }

    if !run_tick {
        return;
    }

    // 2. Classic round tick.
    let game_byte = match read.level.game {
        Game::K1 => 0,
        Game::Tsl => 1,
    };
    let taken = read.damage_taken.0;
    let difficulty = if taken.party() <= 75 {
        0
    } else if taken.party() >= 150 {
        2
    } else {
        1
    };
    let friendly_fire = match read.level.friendly_fire {
        FriendlyFire::Off => 0,
        FriendlyFire::Area => 1,
        FriendlyFire::Full => 2,
    };
    let mut ctx_flags = 0u32;
    if read.in_combat.0 {
        ctx_flags |= combat_ctx_flags::IN_COMBAT;
    }
    if write.step_view.party_solo {
        ctx_flags |= combat_ctx_flags::SOLO;
    }
    if write.step_view.door_used {
        ctx_flags |= combat_ctx_flags::DOOR_USED;
    }
    let ctx = CombatStepCtx {
        now_ms: now,
        tick,
        dt_ms,
        flags: ctx_flags,
        active_count: snap.actors.len().min(usize::from(u16::MAX)) as u16,
        game: game_byte,
        difficulty,
        friendly_fire,
        party_damage_pct: taken.party(),
        enemy_damage_pct: taken.enemies(),
        conversations: read.scene_held.world_conversations,
        ..CombatStepCtx::default()
    };

    let ecs_host = EcsHost::new(now, tick, false, &snap, &read, &mut write, true);
    let mut host = Host::from_ecs(ecs_host, rules);
    combat_tick(&mut host, &ctx);
    let muts = host.finish_ecs();
    apply_deferred_muts(&mut entities, muts, now, u32::from(MOD_INDEX));
}

fn run_staged_actions(
    host: &mut Host<'_>,
    snap: &EcsSnapshot,
    read: &ClassicReadResources<'_>,
    staged: &[ClassicInputAction],
    now: u64,
    paused: bool,
) {
    let lent = read.party_leader.0;
    for item in staged {
        match item {
            ClassicInputAction::Mod(m) => {
                let avatars = snap.actors.values().map(|a| (a.id, a.avatar));
                let Some(actor) = body_of(m.seat, avatars, lent) else {
                    continue;
                };
                let target_id = snap
                    .actors
                    .get(&actor.0)
                    .and_then(|a| a.fighter.target)
                    .map_or(NO_ID, |t| t.0);
                let slice =
                    &m.payload[..m.payload.len().min(sim_core::hooks::MAX_MOD_ACTION_PAYLOAD)];
                let ctx = ActionCtx {
                    now_ms: now,
                    inputs: m.mod_inputs,
                    actor: actor.0,
                    target: target_id,
                    tag: m.tag,
                    payload_len: slice.len() as u16,
                    reserved: ActionCtx::encode_caller(m.seat.0, paused),
                };
                host.set_caller_seat(Some(m.seat));
                on_action(host, &ctx, slice);
                host.set_caller_seat(None);
            }
            ClassicInputAction::UseItem(u) => {
                let avatars = snap.actors.values().map(|a| (a.id, a.avatar));
                let Some(actor) = body_of(u.seat, avatars, lent) else {
                    continue;
                };
                let actor_target = snap
                    .actors
                    .get(&actor.0)
                    .and_then(|a| a.fighter.target)
                    .map_or(NO_ID, |t| t.0);
                let ctx = ActionCtx {
                    now_ms: now,
                    inputs: u.mod_inputs,
                    actor: actor.0,
                    target: actor_target,
                    tag: 0,
                    payload_len: 0,
                    reserved: ActionCtx::encode_caller(u.seat.0, paused),
                };
                let action = ClassicAction::UseConsumable(UseConsumable {
                    kind: u.kind,
                    flags: use_consumable_flags::FREE,
                    target: u.target,
                    item_id: u.item_id,
                    actor: u.actor,
                });
                host.set_caller_seat(Some(u.seat));
                actions::run(host, &ctx, action);
                host.set_caller_seat(None);
            }
        }
    }
}
