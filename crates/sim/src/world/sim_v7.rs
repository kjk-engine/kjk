//! Sim ABI v7 host runtime: deterministic `"kjk_sim"` query implementation,
//! typed runtime `ModSettings`, validated `SimCmd` executor, and
//! `kjk_combat_tick` / `kjk_on_mode_change` / ABI v7 `kjk_on_action` dispatch
//! (PR 5.2).

use crate::kept::KeepsQueries as _;
use crate::math::DetFloat as _;
use std::cell::OnceCell;
use std::collections::BTreeMap;
use std::sync::Arc;

use bevy_ecs::prelude::*;
use collision::UNIT;
use script_ncs::vm::ObjectId;
use sim_core::campaign::{Campaign, ModRequest};
use sim_core::cold_cx::{ColdCx, DeferredModEvent, Moment, PausedCx};
use sim_core::hooks::wasm::{
    SIM_ERR_INVALID_CMD, SIM_ERR_NOT_FOUND, SIM_ERR_PAUSED_FORBIDDEN, SIM_ERR_PERMISSION,
};
use sim_core::hooks::{
    CombatSheetView, CombatStepCtx, CombatantEntry, ConsumableEntry, ExtraDamageView,
    ModCombatExchangeEntry, ModCombatLogEntry, ModFloatingFeedbackEntry, ModeChangeCtx, NO_ID,
    OnHitView, PendingModNotice, RoundAnimResult, ScriptQueueHead, SimActorSummary,
    SimSettingValue, SimV7Host, UNTYPED, ValidatedSimCmd, WeaponView, actor_flags, advance_status,
    blow_flags, cast_flags, cc_flags, combat_ctx_flags, combatant_flags, consumable_flags,
    consumable_kind, exchange_flags, mode_change_flags, nav_flags, pause_flags, relation,
    script_action_kind, script_event_flags, script_event_kind, script_queue_flags, sheet_flags,
    temp_mod_flags, weapon_flags, weapon_flags_ext,
};
use sim_world::classic_bridge::{
    CREATURE_SIZE_MEDIUM, DEFAULT_EXCHANGE_DURATION_MS, MAX_EXCHANGE_DURATION_MS,
    MAX_MOD_BLOW_DAMAGE, MAX_TEMP_ATTACKS_DELTA, MAX_TEMP_MOD_DELTA, MAX_TEMP_MOD_DURATION_MS,
    MAX_TEMP_SHIELD_POINTS, delivery_to_u8, u8_to_delivery, weapon_reach_m,
};
use sim_world::{
    ClassicInputAction, ClassicModAction, ClassicScriptCmd, ClassicSimOps, ClassicStepView,
    ClassicUseItem,
};

use super::mod_campaign::{CampaignBackend, Reader, Stores};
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
    Ability, DAMAGE_TYPES, Delivery, Sheet, build, feats, flags as sheet_fl,
};
use crate::combat::{Fighter, gear, mind};
use crate::hooks::{Hooks, ModNoticeSink};
use crate::input::Seat;
use crate::math;
use crate::module::{ObjectData, Side};
use crate::notice::{Notice, Notices};
use crate::script::actions::{
    Action as ScriptAction, Goal, Target as ScriptTarget, Use as ScriptUse,
};
use crate::script::effects::{Hold, blows};
use crate::script::hooks::Hook as ScriptHook;
use crate::script::{Cast, CastDelivery, Pending, last};
use crate::snapshot::SimId;

pub(crate) use sim_world::ground_nav::{ModFacingGoals, ModNavGoals};
pub use sim_world::mod_state::ModSettings;
pub(crate) use sim_world::mod_state::{
    MAX_BUFFERED_MOD_RECORDS, ModCombatExchangeBuffer, ModCombatLogBuffer,
    ModFloatingFeedbackBuffer, ModPauseState, ModWeaponSets, push_capped,
};

#[inline]
pub(crate) fn push_capped_exchange(
    buf: &mut Vec<ModCombatExchangeEntry>,
    entry: ModCombatExchangeEntry,
) {
    push_capped(buf, entry, MAX_BUFFERED_MOD_RECORDS);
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

/// Whether the body of a creature is a model of a creature and no human one.
pub(super) fn is_creature_model(facts: &ObjectData) -> bool {
    facts.has_creature_model()
}

/// `SimActorSummary::life` and the flag for it.
fn life_for_mods(life: Life) -> (u8, u32) {
    match life {
        Life::Alive => (0, actor_flags::ALIVE),
        Life::Dead => (1, actor_flags::DEAD),
        Life::Downed => (2, actor_flags::DOWNED),
        Life::Unconscious => (3, actor_flags::UNCONSCIOUS),
    }
}

impl ActorSnap {
    fn from_world(world: &mut World, now: u64) -> BTreeMap<u32, ActorSnap> {
        let book = Arc::clone(&world.resource::<RuleBookRes>().0);
        let lent = super::lent(&world.resource::<super::scripts::Scripts>().state.party);
        let mut map = BTreeMap::new();
        let mut q = world.kept::<(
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
            let personal_space_m = super::movement::personal_space(object).fmax(0.25);
            let in_party = super::in_party(avatar, &fighting.0);
            let faction = fighting.0.faction.unwrap_or(effective.faction);
            let side = Side {
                id: id.0.0,
                faction,
                party: in_party,
            };
            let creature_model = facts.as_ref().is_some_and(|f| is_creature_model(f));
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
        let mut q = world.kept_filtered::<(&Id, &Object), Without<Fighting>>();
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
    let mut q = world.kept::<&Object>();
    level.states(q.iter(world).map(|object| (object.index, &object.state)))
}

/// The events and the notices of hooks that ran with a [`WorldSimV7Host`].
#[derive(Default)]
struct ColdOut {
    events: Vec<DeferredModEvent>,
    /// The notices of finished calls, each with the index of its mod.
    notices: Vec<(u32, PendingModNotice)>,
    /// The notices of the running call.
    current: Vec<PendingModNotice>,
    /// What undoes the changes of the running call.
    paused: PausedCx,
}

impl ColdOut {
    /// Puts the events into the queue for `Stage::ModEvents`, and the notices among those of
    /// the tick.
    fn tell(self, world: &mut World) {
        if !self.events.is_empty() {
            let mut queue = world.resource_mut::<crate::kv::DeferredModEvents>();
            queue.0.extend(self.events);
        }
        if self.notices.is_empty() {
            return;
        }
        let seats = world.resource::<SeatsHeld>().0;
        let mut sink = ModNoticeSink::new();
        for (mod_index, notice) in self.notices {
            if let Ok(mod_index) = u16::try_from(mod_index) {
                sink.push(
                    notice.seat.map(Seat),
                    mod_index,
                    notice.tag,
                    notice.payload,
                    seats,
                );
            }
        }
        let mut notices = world.resource_mut::<Notices>();
        for (seat, notice) in sink.drain() {
            notices.0.push((seat, Notice::Mod(notice)));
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
    pending_cmds: Vec<(u32, ValidatedSimCmd)>,
    /// What the hooks told with `emit_event` and `emit_notice`.
    cold: ColdOut,
    /// What the hooks can read of the campaign and of the vehicles. Only `kjk_on_action` can.
    campaign: Option<&'a dyn Campaign>,
    /// What the hooks asked for in this tick.
    requests: Vec<ModRequest>,
    /// The moment that an event of a hook gets.
    moment: Moment,
    /// The priority of the hook that runs. It orders the events of a tick.
    priority: i32,
    /// Seat calling the currently executing `kjk_on_action` hook, if any
    /// (used by [`SimV7Host::may_command`]).
    caller_seat: Option<Seat>,
    /// Entity IDs currently at a Pazaak table (playing or watching) omitted
    /// from `list_active_combatants` during `kjk_combat_tick`.
    pazaak_busy: Vec<u32>,
    /// Lazily built list of all active combatants in deterministic order.
    combatants: OnceCell<Vec<CombatantEntry>>,
    /// Frozen Step 1 cross-seam neighbor view (`PR 4.1b` / `H4` / `H9`).
    portal_neighbors: Option<&'a sim_world::PortalNeighborView>,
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
            cold: ColdOut::default(),
            campaign: None,
            requests: Vec::new(),
            moment: Moment::default(),
            priority: 0,
            caller_seat: None,
            pazaak_busy: Vec::new(),
            combatants: OnceCell::new(),
            portal_neighbors: None,
        }
    }

    fn at(mut self, moment: Moment) -> Self {
        self.moment = moment;
        self
    }

    /// Lets the hooks read the campaign and ask for changes. `requests` has what the mods asked
    /// for before in this tick, which counts for the limits.
    fn with_campaign(mut self, campaign: &'a dyn Campaign, requests: Vec<ModRequest>) -> Self {
        self.campaign = Some(campaign);
        self.requests = requests;
        self
    }

    /// Runs `f` with the context of the running call of the mod `mod_index`.
    fn cold_cx<R>(&mut self, mod_index: u32, f: impl FnOnce(ColdCx<'_>) -> R) -> Option<R> {
        let mod_id = self.mod_ids.get(&mod_index)?;
        let mut backend = CampaignBackend {
            inner: crate::kv::WorldColdBackend {
                kv: self.mod_kv,
                components: self.components,
                events: &mut self.cold.events,
                notices: &mut self.cold.current,
            },
            campaign: self.campaign,
            requests: &mut self.requests,
            is_paused: self.paused,
            elsewhere: None,
        };
        let cx = ColdCx::new(
            mod_id.as_str(),
            mod_index,
            self.priority,
            false,
            &mut backend,
        );
        let earlier = std::mem::take(&mut self.cold.paused);
        Some(f(cx.at(self.moment).resume(earlier)))
    }

    fn with_portal_neighbors(
        mut self,
        portal_neighbors: Option<&'a sim_world::PortalNeighborView>,
    ) -> Self {
        self.portal_neighbors = portal_neighbors;
        self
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
                    Relation::Outsider { .. } | Relation::Open | Relation::Protected => {
                        flags |= combatant_flags::NEUTRAL;
                    }
                }
            } else {
                flags |= combatant_flags::NEUTRAL;
            }
            match snap.fighter.life {
                Life::Alive => flags |= combatant_flags::ALIVE,
                Life::Downed => flags |= combatant_flags::DOWNED,
                Life::Unconscious => flags |= combatant_flags::UNCONSCIOUS,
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

    fn take_cmds(&mut self) -> Vec<(u32, ValidatedSimCmd)> {
        std::mem::take(&mut self.pending_cmds)
    }

    fn standing(&self) -> Option<crate::module::Standing<'_>> {
        self.level.standing(&self.scripts_state.reputation)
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
    fn with_cold(&mut self, mod_index: u32, f: &mut dyn FnMut(&mut ColdCx<'_>)) {
        let paused = self.cold_cx(mod_index, |mut cx| {
            f(&mut cx);
            cx.pause()
        });
        self.cold.paused = paused.unwrap_or_else(PausedCx::default);
    }

    fn end_cold(&mut self, mod_index: u32, is_good: bool) {
        self.cold_cx(mod_index, |cx| match is_good {
            true => cx.commit(),
            false => cx.rollback(),
        });
        let told = self.cold.current.drain(..);
        (self.cold.notices).extend(told.map(|notice| (mod_index, notice)));
    }

    fn is_paused(&self) -> bool {
        self.paused
    }

    fn list_active_combatants(&self, out: &mut Vec<CombatantEntry>) {
        out.clear();
        out.extend_from_slice(self.combatants_slice());
    }

    fn read_actor_summary(&self, entity_id: u32) -> Option<SimActorSummary> {
        let Some(snap) = self.actors.get(&entity_id) else {
            if let Some(obj) = self.objects.get(&entity_id) {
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
            }
            // Cross-seam target lookup via frozen Step 1 `PortalNeighborView` (`H4`).
            let (_, pose) = self.portal_neighbors?.find_entity(SimId(entity_id))?;
            let (life, mut af) = life_for_mods(pose.life);
            if pose.side.party {
                af |= actor_flags::IN_PARTY;
            } else if let Some(anchor) = self.party_anchor()
                && crate::module::relation(self.standing(), anchor.side, pose.side)
                    == Relation::Hostile
            {
                af |= actor_flags::HOSTILE_TO_PARTY;
            }
            return Some(SimActorSummary {
                pos_m: math::scale(pose.pos_in_observer_units, UNIT),
                personal_space_m: 0.75,
                entity_id: pose.id.0,
                target_id: NO_ID,
                hp: pose.hp,
                max_hp: pose.max_hp,
                actor_flags: af,
                faction: pose.side.faction,
                life,
                driver_seat: u8::MAX,
                ..SimActorSummary::default()
            });
        };
        let f = &snap.fighter;
        let sheet = &snap.effective;
        let (life, mut af) = life_for_mods(f.life);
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
        if f.lock.is_some() {
            af |= actor_flags::HELD;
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
            life,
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
                    let is_member = |id| self.actors.get(&id).is_some_and(|a| a.in_party);
                    let state = self.scripts_state;
                    if !item_accessible_to_actor(state, item, entity_id, true, &is_member) {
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
                Relation::Outsider { .. } | Relation::Open | Relation::Protected => {
                    relation::OUTSIDER
                }
            };
            return Some(code);
        }
        if let Some(obj) = self.objects.get(&b) {
            return Some(if obj.attackable {
                relation::HOSTILE
            } else {
                relation::OUTSIDER
            });
        }
        let (_, pose) = self.portal_neighbors?.find_entity(SimId(b))?;
        Some(
            match crate::module::relation(self.standing(), sa.side, pose.side) {
                Relation::Itself => relation::ITSELF,
                Relation::Party => relation::PARTY,
                Relation::Hostile => relation::HOSTILE,
                Relation::Outsider { .. } | Relation::Open | Relation::Protected => {
                    relation::OUTSIDER
                }
            },
        )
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
        if let Some(obj) = self.objects.get(&b) {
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
            return Some(false);
        }
        // Cross-seam LOS via both cells' static collision + Step 1 door states (`H4`/`H9`).
        let (neighbor, pose) = self.portal_neighbors?.find_entity(SimId(b))?;
        let portal_eye = [
            neighbor.portal_entry_units[0],
            neighbor.portal_entry_units[1],
            sa.eye_units[2],
        ];
        if !self.level.sees(self.door_states, sa.eye_units, portal_eye) {
            return Some(false);
        }
        let nbr_from = neighbor.to_neighbor.apply_units(portal_eye);
        let nbr_to = neighbor.to_neighbor.apply_units([
            pose.pos_in_observer_units[0],
            pose.pos_in_observer_units[1],
            pose.pos_in_observer_units[2] + 36.0,
        ]);
        let nbr_doors =
            (!neighbor.door_states.is_empty()).then_some(neighbor.door_states.as_slice());
        Some(neighbor.level.sees(nbr_doors, nbr_from, nbr_to))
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
        if let Some(obj) = self.objects.get(&b) {
            let soles_m = [
                sa.pos_m[0],
                sa.pos_m[1],
                sa.pos_m[2] + rules::movement::body::SOLE_Z * UNIT,
            ];
            let d_center = math::length(math::sub(obj.pos_m, soles_m));
            let d_use = obj
                .facts
                .nearest_use_point(soles_m)
                .map_or(d_center, |pt| math::length(math::sub(pt, soles_m)));
            return Some(d_center.fmin(d_use));
        }
        let (_, pose) = self.portal_neighbors?.find_entity(SimId(b))?;
        let target_m = math::scale(pose.pos_in_observer_units, UNIT);
        Some(math::length(math::sub(target_m, sa.pos_m)))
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
        Some(build_script_queue_head(self.scripts_state, entity_id))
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
            || !self.components.takes(table_idx, SimId(entity_id))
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
        self.pending_cmds.push((mod_index, cmd));
        Ok(())
    }
}

fn build_script_queue_head(
    scripts_state: &crate::script::State,
    entity_id: u32,
) -> ScriptQueueHead {
    let Some(queue) = scripts_state.actions.get(&entity_id) else {
        return ScriptQueueHead::default();
    };
    let queue_len = queue.len().min(usize::from(u16::MAX)) as u16;
    let Some(front) = queue.first() else {
        return ScriptQueueHead::default();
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
            if matches!(to, ScriptTarget::Object(_))
                && let Some(goal) = scripts_state.goals.get(&entity_id)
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
    head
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
fn apply_sim_cmds(world: &mut World, cmds: Vec<(u32, ValidatedSimCmd)>, now: u64, paused: bool) {
    if cmds.is_empty() {
        return;
    }
    let seat_count = world.resource::<SeatsHeld>().0;
    let mut notice_sink = ModNoticeSink::new();
    let mut actors_by_id: BTreeMap<u32, Entity> = world
        .kept::<(Entity, &Id)>()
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
        // Cross-seam RTwP ranged blow (`H4` / `M4-10`): emit deterministic Step 3
        // `CrossCellRangedEffect` intent when target stands in an adjacent active cell!
        let cross_cell = world
            .get_resource::<sim_world::PortalNeighborView>()
            .and_then(|pn| pn.find_entity(SimId(c.target)))
            .filter(|(_, pose)| pose.life == Life::Alive)
            .map(|(nbr, _)| nbr.neighbor_cell);
        if let Some(target_cell) = cross_cell {
            let landed = matches!(c.outcome, 1..=3);
            let damage = if landed {
                c.damage.clamp(0, MAX_MOD_BLOW_DAMAGE)
            } else {
                0
            };
            if damage > 0 {
                let source_cell = world
                    .get_resource::<sim_world::UniversePartyView>()
                    .map_or(crate::CellId::ROOT, |pv| pv.local_cell);
                if let Some(mut overlay) = world.get_resource_mut::<sim_world::CampaignOverlay>() {
                    overlay.push(sim_world::CampaignIntent::CrossCellRangedEffect {
                        source_cell,
                        target_cell,
                        attacker: SimId(c.attacker),
                        target: SimId(c.target),
                        damage,
                        knockdown_ms: 0,
                        spell_row: None,
                    });
                }
            }
        }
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
        silent: c.flags & blow_flags::SILENT != 0,
        aimed: false,
    };
    world.resource_mut::<Hits>().0.push(Hit {
        attacker: SimId(c.attacker),
        target: SimId(c.target),
        source: Source::PreResolved(pre),
        point,
        direction,
    });
}

fn exec_play_exchange_visual(
    world: &mut World,
    actors: &BTreeMap<u32, Entity>,
    c: sim_core::hooks::SimCmdPlayCombatExchange,
    now: u64,
) -> Option<(Entity, Option<Entity>, bool, u32)> {
    let &att_ent = actors.get(&c.attacker)?;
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
    Some((att_ent, tgt_ent, tgt_is_fighting, duration_ms))
}

fn exec_play_combat_exchange(
    world: &mut World,
    actors: &BTreeMap<u32, Entity>,
    mod_index: u32,
    c: sim_core::hooks::SimCmdPlayCombatExchange,
    now: u64,
) {
    let Some((att_ent, tgt_ent, tgt_is_fighting, duration_ms)) =
        exec_play_exchange_visual(world, actors, c, now)
    else {
        return;
    };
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
        let immob = f.0.force.stunned(now) || f.0.saber.floored() || f.0.is_held();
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
            .script_module()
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
    if !cheat_free && let Some(module) = level.script_module() {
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
        let are_rivals =
            (world.resource::<sim_world::FactionReputation>().0).parts(c.caster, target_id);
        !(caster_party && target_party) || are_rivals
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

/// Where a body's feet are (metres): the position that a script sees.
fn feet(ps: &crate::motion::MotionState) -> math::Vec3 {
    let [x, y, z] = ps.origin;
    math::scale([x, y, z + crate::motion::SOLE_Z], UNIT)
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
        let immob = f.0.force.stunned(now) || f.0.saber.floored() || f.0.is_held();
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
            .script_module()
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
    if !cheat_free && let Some(module) = level.script_module() {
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
    let to_shaped = match (level.scripts(), level.script_module()) {
        (Some(library), Some(_)) => {
            let shapes = crate::combat::force::Shapes::of(Some(&**library));
            shapes.of_mod_row(pending.spell_row).is_some()
                && library.impact(pending.spell_row).is_none()
        }
        _ => true,
    };
    let aimed = (pending.flags & cast_flags::AT_POINT == 0)
        .then(|| world.get::<Player>(*actors.get(&target_id)?))
        .flatten();
    let at = match aimed {
        Some(_) if to_shaped && target_id == caster_id => pending.at(),
        Some(body) if to_shaped => math::scale(body.0.origin, UNIT),
        Some(body) => feet(&body.0),
        None => pending.at(),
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
        delivery: CastDelivery::Script,
    };
    if to_shaped {
        let own_row = level.scripts().and_then(|library| {
            let shapes = crate::combat::force::Shapes::of(Some(&**library));
            let (power, rank) = shapes.of_mod_row(pending.spell_row)?;
            crate::combat::force::own_row(power, rank, library)
        });
        if let Some(row) = own_row {
            let stand_in = Cast {
                row,
                ..cast.clone()
            };
            world
                .resource_mut::<super::scripts::StandIns>()
                .0
                .push(stand_in);
        }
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
    let launched = &book.grenades.launched;
    let base = sim_world::muzzle(&caster_ps, throw_rules.muzzle);
    let dx = target_u[0] - base[0];
    let dy = target_u[1] - base[1];
    let dz = target_u[2] - base[2];
    let horiz = (dx * dx + dy * dy).sqrt();
    let dist_m = (dx * dx + dy * dy + dz * dz).sqrt() * UNIT;
    let g = book.movement.air.gravity;
    let speed_mps = (launched.speed_per_log * collision::trig::ln(dist_m.fmax(1.0))
        + launched.speed_base)
        .fmax(1.0);
    let max_flight_s = (book.grenades.flight.fuse_ms as f32 / 1000.0).fmax(0.20);
    let flight_s = (dist_m / speed_mps).clamp(0.20, max_flight_s);
    // The grenade bursts at the first step after its fuse. A whole number of
    // steps lets it burst at its target and not some way past it.
    let step_ms = u64::from(world.resource::<Clock>().msec.max(1));
    let fuse_ms = ((flight_s * 1000.0).ceil() as u64).next_multiple_of(step_ms);
    let flight_s = fuse_ms as f32 / 1000.0;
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
    let weapon = super::sheet_of(
        world.get::<PlayerSheet>(caster_ent),
        world.get::<Object>(caster_ent),
    )
    .main_weapon();
    let Some(bolt_id) = world.resource_mut::<super::NextId>().take() else {
        return;
    };
    if let Some(mut f) = world.entity_mut(caster_ent).get_mut::<Fighting>() {
        f.0.pack.last = (spell_row, now);
    }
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
        let mut query = world.kept::<(Entity, &Id, &mut Fighting)>();
        for (entity, id, mut fighting) in query.iter_mut(world) {
            let Some(pending) = fighting.0.force.pending_cast else {
                continue;
            };
            let immob =
                fighting.0.force.stunned(now) || fighting.0.saber.floored() || fighting.0.is_held();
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
        .kept_filtered::<(Entity, &Id), With<Fighting>>()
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
    duration_ms: u16,
    flags: u16,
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
            duration_ms,
            flags,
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
    duration_ms: u16,
    close: bool,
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
    if classic_grenade_deduction_limit(world, item_id, spell_row).is_none() {
        return;
    }
    let tick = world.resource::<Clock>().tick;
    let target_id = if target == NO_ID { actor } else { target };
    face_consumable_target(world, actors, actor, actor_ent, target_id);
    if let Some(mut f) = world.entity_mut(actor_ent).get_mut::<Fighting>() {
        f.0.combat_until = f.0.combat_until.max(now + crate::combat::COMBAT_MS);
    }
    let flags = if close {
        super::ground_nav::EXCHANGE_FLAG_CLOSE_THROW
    } else {
        0
    };
    push_consumable_exchange(
        world,
        actors,
        actor,
        actor_ent,
        target,
        target_id,
        spell_row,
        true,
        release_ms,
        duration_ms,
        flags,
        now,
        tick,
    );
}

#[allow(clippy::too_many_arguments)]
fn exec_lob_grenade(
    world: &mut World,
    actors: &BTreeMap<u32, Entity>,
    actor: u32,
    target: u32,
    target_pos_m: [f32; 3],
    item_id: u32,
    spell_row: u16,
    now: u64,
) {
    let Some(&actor_ent) = actors.get(&actor) else {
        return;
    };
    let can_throw = world.get::<Fighting>(actor_ent).is_some_and(|f| {
        f.0.alive() && !(f.0.force.stunned(now) || f.0.saber.floored() || f.0.is_held())
    });
    // A grenade that could not be numbered stays with its holder.
    if !can_throw || !world.resource::<super::NextId>().any_left() {
        return;
    }
    let Some(spell_row) = deduct_consumable_item(world, actor, item_id, false, spell_row) else {
        return;
    };
    if spell_row == 0 {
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

#[allow(clippy::too_many_arguments)]
fn exec_start_item_use(
    world: &mut World,
    actors: &BTreeMap<u32, Entity>,
    actor: u32,
    target: u32,
    item_id: u32,
    spell_row: u16,
    impact_ms: u16,
    duration_ms: u16,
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
    if classic_grenade_deduction_limit(world, item_id, spell_row).is_none() {
        return;
    }
    let tick = world.resource::<Clock>().tick;
    let target_id = if target == NO_ID { actor } else { target };
    face_consumable_target(world, actors, actor, actor_ent, target_id);
    push_consumable_exchange(
        world,
        actors,
        actor,
        actor_ent,
        target,
        target_id,
        spell_row,
        false,
        impact_ms,
        duration_ms,
        0,
        now,
        tick,
    );
}

#[allow(clippy::too_many_arguments)]
fn exec_apply_item_use(
    world: &mut World,
    actors: &BTreeMap<u32, Entity>,
    actor: u32,
    target: u32,
    item_id: u32,
    spell_row: u16,
    instant: bool,
    now: u64,
) {
    let Some(&actor_ent) = actors.get(&actor) else {
        return;
    };
    let can_use = world.get::<Fighting>(actor_ent).is_some_and(|f| {
        f.0.alive()
            && (instant || !(f.0.force.stunned(now) || f.0.saber.floored() || f.0.is_held()))
    });
    if !can_use {
        return;
    }
    let Some(spell_row) = deduct_consumable_item(world, actor, item_id, false, spell_row) else {
        return;
    };
    if spell_row == 0 {
        return;
    }
    let target_id = if target == NO_ID { actor } else { target };
    let at = actors
        .get(&target_id)
        .and_then(|&e| world.get::<Player>(e))
        .map_or([0.0; 3], |p| feet(&p.0));
    if let Some(mut f) = world.entity_mut(actor_ent).get_mut::<Fighting>() {
        let stamp = if f.0.pack.last.0 == spell_row && f.0.pack.last.1 >= now {
            f.0.pack.last.1.saturating_add(1)
        } else {
            now.max(1)
        };
        f.0.pack.last = (spell_row, stamp);
    }
    world.resource_mut::<super::scripts::Casts>().0.push(Cast {
        caster: ObjectId(actor),
        row: spell_row,
        target: ObjectId(target_id),
        at,
        caught: vec![ObjectId(target_id)],
        rolled: Vec::new(),
        from_item: true,
        area_effect: None,
        delivery: CastDelivery::Script,
    });
}

fn exec_cancel_item_exchange(world: &mut World, actor: u32) {
    world
        .resource_mut::<super::ground_nav::ActiveCombatExchanges>()
        .entries
        .retain(|e| {
            !(e.attacker == SimId(actor)
                && matches!(
                    e.kind,
                    super::ground_nav::CombatExchangeKind::ItemUse
                        | super::ground_nav::CombatExchangeKind::GrenadeThrow
                ))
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
    // It may be a grenade, and one that could not be numbered stays with its
    // holder.
    if !world.resource::<super::NextId>().any_left() {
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
        let target_body = actors
            .get(&target_id)
            .and_then(|&e| world.get::<Player>(e))
            .map(|p| p.0);
        let is_grenade = crate::combat::grenades::is_grenade(spell_row);
        face_consumable_target(world, actors, c.actor, actor_ent, target_id);
        if is_grenade {
            if let Some(mut f) = world.entity_mut(actor_ent).get_mut::<Fighting>() {
                f.0.combat_until = f.0.combat_until.max(now + crate::combat::COMBAT_MS);
            }
            let book = Arc::clone(&world.resource::<RuleBookRes>().0);
            let at = target_body.map_or([0.0; 3], |body| math::scale(body.origin, UNIT));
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
                at: target_body.map_or([0.0; 3], |body| feet(&body)),
                caught: vec![ObjectId(target_id)],
                rolled: Vec::new(),
                from_item: true,
                area_effect: None,
                delivery: CastDelivery::Script,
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
            if is_grenade { 0 } else { HALF_ROUND_MS },
            DEFAULT_EXCHANGE_DURATION_MS as u16,
            0,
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
    let mut is_object_target = false;
    let point = if c.flags & nav_flags::USE_TARGET_ENTITY != 0 && c.target != NO_ID {
        if let Some(&tgt_ent) = actors.get(&c.target) {
            if let Some(p) = world.get::<Player>(tgt_ent) {
                p.0.origin
            } else if let Some(facts) = world.get::<Object>(tgt_ent).and_then(|o| o.facts.clone()) {
                is_object_target = true;
                let att_pos_m = world
                    .get::<Player>(actor_ent)
                    .map_or([0.0; 3], |p| math::scale(p.0.origin, UNIT));
                let goal_m = facts.nearest_use_point(att_pos_m).unwrap_or(facts.position);
                math::scale(goal_m, 1.0 / UNIT)
            } else {
                return;
            }
        } else if let Some(portal_pt) = world
            .get_resource::<sim_world::PortalNeighborView>()
            .and_then(|pn| pn.find_entity(SimId(c.target)))
            .map(|(nbr, _)| nbr.portal_entry_units)
        {
            // Cross-seam melee chase (`H4` / `M4-10`): route actor toward connecting portal!
            portal_pt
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
    state.pending.push_back(pending);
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
            && (kit.holder == c.actor
                || (actor_in_party && kit.holder == scripts.state.pack_of(c.actor)));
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
            .kept::<(&Id, Option<&Avatar>)>()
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

    let Some(mine_id) = world.resource_mut::<super::NextId>().take() else {
        return;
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
        scripts.state.use_kit_telling_module(module, c.item_id);
        scripts.invalidate_goods();
        scripts.state.traps.insert(
            mine_id.0,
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
        Id(mine_id),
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

/// Encodes a non-plot, non-mine `Action::UseItem` into the fixed 14-byte
/// `Action::Mod` payload expected by WASM `items.combat` mods (`kjk_on_action`).
fn translate_wasm_use_item(mod_index: u16, kind: u8, who: u32, item: u32, target: u32) -> Action {
    use sim_core::hooks::sim_v7::use_consumable_action;
    Action::Mod {
        mod_index,
        tag: use_consumable_action::TAG,
        payload: use_consumable_action::encode(
            kind,
            use_consumable_action::FREE,
            target,
            item,
            who,
        )
        .to_vec(),
    }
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
    facts
        .used_by_combat_mode()
        .then(|| classify_item_consumable(facts))
        .flatten()
        .map(|(kind, _)| kind)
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
    if !f.0.alive() || f.0.is_held() {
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
    let Some(first_id) = classic_alloc_effect_ids(world, changes.len() as u32) else {
        return;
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
            id: first_id + n as u32,
            at: now,
            third: mod_index,
            subtype: Default::default(),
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
    // A project whose game nobody can pause does not let a mod do it either.
    if !world.resource::<sim_world::party::Pauses>().of_mods() {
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
    let mut q = world.kept::<&mut Fighting>();
    for mut fighting in q.iter_mut(world) {
        end_mod_rounds(&mut fighting.0, mod_index);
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

/// Ends the temporary round modifiers of the mod `mod_index` on `f`, and its
/// round spell shield.
pub(super) fn end_mod_rounds(f: &mut Fighter, mod_index: u16) {
    let mine = |l: &Lasting| l.spell == MOD_ROUND_SPELL && l.third == u32::from(mod_index);
    for slot in &mut f.effects.lasting {
        if slot.as_ref().is_some_and(mine) {
            *slot = None;
        }
    }
    if f.pack.shield.is_some_and(|s| s.row == MOD_ROUND_SPELL) {
        f.pack.shield = None;
    }
}

/// Runs WASM [`sim_core::hooks::ModeChangeHook`] hooks for each
/// `(mod_index, is_active, is_initial)` transition detected during
/// `Stage::ModModeSwitch`.
pub(crate) fn dispatch_mode_changes(
    world: &mut World,
    transitions: &[(u16, bool, bool)],
    now: u64,
    tick: u64,
    paused: bool,
) {
    if transitions.is_empty() || world.resource::<Hooks>().mode_change.is_empty() {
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
    let moment = super::state::moment(world);
    let (cmds, told) = {
        let hooks = world.resource::<Hooks>();
        let scripts = world.resource::<super::scripts::Scripts>();
        let settings = world.resource::<ModSettings>();
        let weapon_sets = world.resource::<ModWeaponSets>();
        let portal_neighbors = world.get_resource::<sim_world::PortalNeighborView>();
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
        )
        .with_portal_neighbors(portal_neighbors)
        .at(moment);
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
                    host.priority = key.priority;
                    hook.on_mode_change(&ctx, is_active, &mut host);
                }
            }
        }
        (host.take_cmds(), std::mem::take(&mut host.cold))
    };
    world.insert_resource(components);
    world.insert_resource(mod_kv);
    told.tell(world);
    apply_sim_cmds(world, cmds, now, paused);
}

/// Populates [`ClassicStepView`] when `Stage::ModModeSwitch` recorded an
/// activation for any built-in ECS combat mode.
pub(crate) fn stage_builtin_mode_transitions(world: &mut World) {
    let has_builtin_activation = world
        .resource::<super::modes::ActiveSimModes>()
        .transitions
        .iter()
        .any(|t| t.is_active && combat_api::is_builtin_index(t.mod_index));
    if !has_builtin_activation {
        return;
    }
    populate_classic_step_view(world, Vec::new(), Vec::new(), false, Vec::new(), false);
}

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
    let mut objects = world.kept::<(&Id, &super::Object)>();
    objects.iter(world).any(|(id, object)| {
        object.kind == crate::module::ObjectKind::Door
            && (doors.contains(&object.index) || battered_ids.contains(&id.0))
    })
}

/// Computes actors who take no part in rounds, and whether every seated player is busy at a
/// Pazaak table. These actors are at a Pazaak table, or in a closed seat of a vehicle.
fn collect_pazaak_busy(world: &mut World) -> (Vec<u32>, bool) {
    let shut_in = super::craft_minds::shut_in(world);
    let tabled = world.resource::<super::Tabled>().0.clone();
    if tabled.is_empty() {
        return (shut_in, false);
    }
    let lent = super::lent(&world.resource::<super::scripts::Scripts>().state.party);
    let mut actors: Vec<(SimId, Option<Seat>)> = world
        .kept_filtered::<(&Id, Option<&Avatar>), With<Fighting>>()
        .iter(world)
        .map(|(id, avatar)| (id.0, avatar.map(|a| a.0)))
        .collect();
    actors.sort_by_key(|(id, _)| *id);
    let avatars = actors.iter().copied();
    let mut seat_bodies: Vec<(Seat, u32)> = Vec::new();
    for &(id, _) in &actors {
        if let Some(seat) = super::scripts::seats::seat_of(id, avatars.clone(), lent) {
            seat_bodies.push((seat, id.0));
        }
    }
    seat_bodies.sort_by_key(|&(seat, _)| seat);
    let mut busy = Vec::new();
    for table in &tabled {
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
        if crate::pazaak::played_by(&tabled, seat, seat_bodies.iter().copied()).is_some()
            && !busy.contains(&body)
        {
            busy.push(body);
        }
    }
    let all_busy =
        !seat_bodies.is_empty() && seat_bodies.iter().all(|&(_, body)| busy.contains(&body));
    busy.extend(shut_in);
    (busy, all_busy)
}

/// Builds the function-pointer table registered into `World` so extracted ECS
/// combat mode plugins can read script-backed state lazily and execute
/// script-coupled commands in exact emission order without depending on `sim`.
pub(crate) fn classic_sim_ops() -> ClassicSimOps {
    ClassicSimOps {
        actor_summary_info: classic_actor_summary_info,
        careers: classic_careers,
        is_perceived: classic_is_perceived,
        script_queue_head: classic_script_queue_head,
        party_info: classic_party_info,
        grenade_deduction_limit: classic_grenade_deduction_limit,
        find_consumable: classic_find_consumable,
        exec_script_cmd: classic_exec_script_cmd,
        alloc_effect_ids: classic_alloc_effect_ids,
        push_feedback: classic_push_feedback,
    }
}

fn classic_actor_summary_info(
    world: &World,
    entity_id: u32,
    driver_seat: u8,
    host_bodies: (Option<SimId>, Option<SimId>),
) -> (bool, u16, i32) {
    let state = &world.resource::<super::scripts::Scripts>().state;
    let is_talking = if state.talk.conversations.is_empty() {
        false
    } else {
        let obj_id = ObjectId(entity_id);
        let pair = [
            host_bodies.0.map_or(ObjectId::INVALID, |id| ObjectId(id.0)),
            host_bodies.1.map_or(ObjectId::INVALID, |id| ObjectId(id.0)),
        ];
        state.talk.conversations.iter().any(|c| {
            c.takes_part(obj_id, pair) || c.asker == obj_id || (c.party && driver_seat != u8::MAX)
        })
    };
    let queue_len = state
        .actions
        .get(&entity_id)
        .map_or(0, |q| q.len().min(usize::from(u16::MAX)) as u16);
    let ai_style = state.party.ai_styles.get(&entity_id).copied().unwrap_or(0);
    (is_talking, queue_len, ai_style)
}

fn classic_careers(world: &World, entity_id: u32) -> Option<([u8; 3], [u8; 3])> {
    let career = world
        .resource::<super::scripts::Scripts>()
        .state
        .careers
        .get(&entity_id)?;
    let mut classes = [u8::MAX; 3];
    let mut levels = [0u8; 3];
    for (i, &(cls, lvl)) in career.iter().take(3).enumerate() {
        classes[i] = cls;
        levels[i] = lvl;
    }
    Some((classes, levels))
}

fn classic_is_perceived(world: &World, observer: u32, other: u32) -> bool {
    world
        .resource::<super::scripts::Scripts>()
        .state
        .perceived
        .get(&observer)
        .is_some_and(|p| p.seen.contains(&other))
}

fn classic_script_queue_head(world: &World, entity_id: u32) -> ScriptQueueHead {
    let state = &world.resource::<super::scripts::Scripts>().state;
    build_script_queue_head(state, entity_id)
}

fn classic_party_info(world: &World) -> (bool, bool, i32) {
    let state = &world.resource::<super::scripts::Scripts>().state;
    (state.party.solo, state.party.restrict, state.pc_level())
}

fn item_accessible_to_actor(
    state: &crate::script::State,
    item: &crate::inventory::Item,
    entity_id: u32,
    in_party: bool,
    is_party_member: &dyn Fn(u32) -> bool,
) -> bool {
    if !in_party {
        return item.holder == entity_id;
    }
    let pack = state.pack_of(entity_id);
    let in_party_bag = item.holder == pack && item.slot.is_none();
    let on_self = item.holder == entity_id;
    // What another player carries for themselves is not for this one.
    let is_shared = state.is_shared_pack(pack);
    let on_party_bag = is_shared
        && item.slot.is_none()
        && is_party_member(item.holder)
        && state.pack_of(item.holder) == pack;
    in_party_bag || on_self || on_party_bag
}

fn classic_grenade_deduction_limit(
    world: &World,
    item_id: u32,
    mut spell_row: u16,
) -> Option<Option<u16>> {
    let level = &world.resource::<Static>().0;
    let state = &world.resource::<super::scripts::Scripts>().state;
    if let Some(item) = state.items.get(&item_id) {
        let cost = level.scripts().and_then(|library| {
            let facts = state.item_facts(library.items(), &item.template)?;
            let spell = facts.spell?;
            if spell_row == 0 {
                spell_row = spell.row;
            }
            Some(spell.cost())
        });
        if spell_row == 0 {
            return None;
        }
        return Some(match cost {
            Some(crate::inventory::Cost::Free) => None,
            Some(crate::inventory::Cost::Charges(per_use)) => {
                Some(u16::from(item.charges / per_use.max(1)))
            }
            _ => {
                if item.infinite {
                    None
                } else {
                    Some(item.stack.max(1))
                }
            }
        });
    }
    let synthetic_item = item_id == 0 || (item_id & 0x8000_0000) != 0;
    if synthetic_item && spell_row != 0 {
        Some(None)
    } else {
        None
    }
}

fn classic_find_consumable(
    world: &World,
    entity_id: u32,
    kind_filter: u8,
    in_party: bool,
    target_item_id: u32,
    is_party_member: &dyn Fn(u32) -> bool,
) -> (bool, Option<ConsumableEntry>) {
    let Some(library) = world.resource::<Static>().0.scripts() else {
        return (false, None);
    };
    let catalog = library.items();
    let state = &world.resource::<super::scripts::Scripts>().state;

    let match_item = |item: &crate::inventory::Item| -> Option<(u16, u16, u16, u8)> {
        if !item_accessible_to_actor(state, item, entity_id, in_party, is_party_member) {
            return None;
        }
        let facts = state.item_facts(catalog, &item.template)?;
        let (kind, spell_row) = classify_item_consumable(facts)?;
        if kind == consumable_kind::MINE && item.slot.is_some() {
            return None;
        }
        let stack_count = if kind == consumable_kind::MINE {
            item.stack
        } else {
            item.uses(facts)
        };
        if stack_count == 0 {
            return None;
        }
        if kind_filter != consumable_kind::ALL && kind != kind_filter {
            return None;
        }
        Some((spell_row, facts.base_item, stack_count, kind))
    };

    let make_entry = |item_id: u32,
                      template: &str,
                      spell_row: u16,
                      base_item: u16,
                      stack_count: u16,
                      kind: u8| {
        let hash = blake3::hash(template.as_bytes());
        let label_hash = u32::from_le_bytes(hash.as_bytes()[..4].try_into().unwrap());
        ConsumableEntry {
            item_id,
            label_hash,
            spell_row,
            base_item,
            stack_count,
            kind,
            dc: 0,
        }
    };

    if target_item_id != 0 {
        if let Some(item) = state.items.get(&target_item_id)
            && let Some((spell_row, base_item, stack_count, kind)) = match_item(item)
        {
            return (
                true,
                Some(make_entry(
                    target_item_id,
                    item.template.as_str(),
                    spell_row,
                    base_item,
                    stack_count,
                    kind,
                )),
            );
        }
        let any_script_entry = state.items.values().any(|item| match_item(item).is_some());
        return (any_script_entry, None);
    }

    // `state.items` is a `BTreeMap` in ascending `item_id` order, so the first
    // matching entry is always the smallest ID.
    for (&item_id, item) in state.items.iter() {
        if let Some((spell_row, base_item, stack_count, kind)) = match_item(item) {
            return (
                true,
                Some(make_entry(
                    item_id,
                    item.template.as_str(),
                    spell_row,
                    base_item,
                    stack_count,
                    kind,
                )),
            );
        }
    }
    (false, None)
}

fn classic_exec_script_cmd(
    world: &mut World,
    actors_by_id: &BTreeMap<u32, Entity>,
    mod_index: u32,
    now: u64,
    cmd: ClassicScriptCmd,
) {
    match cmd {
        ClassicScriptCmd::StartCastPower(c) => {
            exec_start_cast_power(world, actors_by_id, c, now);
        }
        ClassicScriptCmd::UseConsumable(c) => {
            exec_use_consumable(world, actors_by_id, c);
        }
        ClassicScriptCmd::StartGrenadeThrow {
            actor,
            target,
            item_id,
            spell_row,
            release_ms,
            duration_ms,
            close,
        } => {
            exec_start_grenade_throw(
                world,
                actors_by_id,
                actor,
                target,
                item_id,
                spell_row,
                release_ms,
                duration_ms,
                close,
                now,
            );
        }
        ClassicScriptCmd::LobGrenade {
            actor,
            target,
            target_pos_m,
            item_id,
            spell_row,
        } => {
            exec_lob_grenade(
                world,
                actors_by_id,
                actor,
                target,
                target_pos_m,
                item_id,
                spell_row,
                now,
            );
        }
        ClassicScriptCmd::StartItemUse {
            actor,
            target,
            item_id,
            spell_row,
            impact_ms,
            duration_ms,
        } => {
            exec_start_item_use(
                world,
                actors_by_id,
                actor,
                target,
                item_id,
                spell_row,
                impact_ms,
                duration_ms,
                now,
            );
        }
        ClassicScriptCmd::ApplyItemUse {
            actor,
            target,
            item_id,
            spell_row,
            instant,
        } => {
            exec_apply_item_use(
                world,
                actors_by_id,
                actor,
                target,
                item_id,
                spell_row,
                instant,
                now,
            );
        }
        ClassicScriptCmd::CancelItemExchange { actor } => {
            exec_cancel_item_exchange(world, actor);
        }
        ClassicScriptCmd::LayMine(c) => {
            exec_lay_mine(world, actors_by_id, c, now);
        }
        ClassicScriptCmd::SwitchWeaponSet(c) => {
            exec_switch_weapon_set(world, actors_by_id, c, now);
        }
        ClassicScriptCmd::ForceLeap(c) => {
            super::ground_nav::start_force_leap(world, actors_by_id, mod_index, c, now);
        }
        ClassicScriptCmd::AdvanceScriptAction(c) => {
            exec_advance_script_action(world, c);
        }
        ClassicScriptCmd::FireScriptEvent(c) => {
            exec_fire_script_event(world, actors_by_id, c);
        }
    }
}

fn classic_alloc_effect_ids(world: &mut World, count: u32) -> Option<u32> {
    let mut scripts = world.resource_mut::<super::scripts::Scripts>();
    scripts.state.next_effect.take_many(count)
}

fn classic_push_feedback(world: &mut World, feedback: Vec<sim_world::Feedback>) {
    if !feedback.is_empty() {
        let mut prog = world.resource_mut::<Progressed>();
        Arc::make_mut(&mut prog.0).feedback.extend(feedback);
    }
}

/// Populates [`ClassicStepView`] with minimal per-step routing metadata and
/// refreshes [`sim_world::PartyLeader`] so built-in ECS combat mode plugins
/// always see the current party leader even outside `RunningStages`.
fn populate_classic_step_view(
    world: &mut World,
    staged_actions: Vec<ClassicInputAction>,
    active_builtin_combat_modes: Vec<u16>,
    door_used_flag: bool,
    pazaak_busy: Vec<u32>,
    all_seats_in_pazaak: bool,
) {
    let lent = super::lent(&world.resource::<super::scripts::Scripts>().state.party);
    world.resource_mut::<sim_world::PartyLeader>().0 = lent;

    let mut view = world.resource_mut::<ClassicStepView>();
    view.populated = true;
    view.door_used = door_used_flag;
    view.active_builtin_combat_modes = active_builtin_combat_modes;
    view.pazaak_busy = pazaak_busy;
    view.all_seats_in_pazaak = all_seats_in_pazaak;
    view.actions = staged_actions;
}

/// Runs live (unpaused) WASM `Action::Mod` and `kjk_combat_tick` hooks, and
/// stages [`ClassicStepView`] for built-in ECS combat mode plugins.
pub(crate) fn run_mod_combat_stage(world: &mut World) {
    world.resource_mut::<ClassicStepView>().clear();

    let clock = world.resource::<Clock>();
    let now = clock.time_ms;
    let tick = clock.tick;
    let dt_ms = clock.msec;

    let scene_held = world.resource::<super::scene::Held>().world;
    let in_minigame = world.resource::<super::minigame::Minigame>().0.is_some();
    if !scene_held && !in_minigame {
        tick_pending_classic_casts(world, now);
    }

    let (wasm_actions, builtin_actions, active_wasm_combat_mods, active_builtin_combat_modes) = {
        let hooks = world.resource::<Hooks>();
        let modes = world.resource::<super::modes::ActiveSimModes>();
        let level = &world.resource::<Static>().0;
        let scripts = world.resource::<super::scripts::Scripts>();
        let inputs = &world.resource::<Inputs>().0;
        let items_provider = items_combat_provider(hooks, modes);
        let has_wasm_action = !hooks.action.is_empty();
        let has_wasm_tick = !hooks.combat_tick.is_empty();

        let mut wasm_acts: Vec<(Seat, Action)> = Vec::new();
        let mut builtin_acts: Vec<ClassicInputAction> = Vec::new();

        for (seat, action) in inputs.actions() {
            match action {
                Action::Mod {
                    mod_index,
                    tag,
                    payload,
                } => {
                    if combat_api::is_builtin_index(*mod_index) {
                        if hooks
                            .sim_modes
                            .iter()
                            .any(|spec| spec.mod_index == *mod_index)
                        {
                            let extra = inputs.get(*seat).map_or(0, |cmd| cmd.extra);
                            builtin_acts.push(ClassicInputAction::Mod(ClassicModAction {
                                seat: *seat,
                                mod_index: *mod_index,
                                tag: *tag,
                                payload: payload.clone(),
                                mod_inputs: hooks.mod_inputs(u32::from(*mod_index), extra),
                                passes_break: hooks.action_passes_break(*mod_index, *tag),
                            }));
                        }
                    } else if has_wasm_action {
                        wasm_acts.push((*seat, action.clone()));
                    }
                }
                Action::UseItem { who, item, target } => {
                    if let Some(mod_index) = items_provider
                        && let Some(kind) = combat_use_item_kind(level, &scripts.state, *item)
                    {
                        if combat_api::is_builtin_index(mod_index) {
                            let extra = inputs.get(*seat).map_or(0, |cmd| cmd.extra);
                            builtin_acts.push(ClassicInputAction::UseItem(ClassicUseItem {
                                seat: *seat,
                                mod_index,
                                kind,
                                actor: *who,
                                item_id: *item,
                                target: *target,
                                mod_inputs: hooks.mod_inputs(u32::from(mod_index), extra),
                            }));
                        } else if has_wasm_action {
                            wasm_acts.push((
                                *seat,
                                translate_wasm_use_item(mod_index, kind, *who, *item, *target),
                            ));
                        }
                    }
                }
                _ => {}
            }
        }

        let mut wasm_combat: Vec<u16> = Vec::new();
        let mut builtin_combat: Vec<u16> = Vec::new();
        if !scene_held && !in_minigame {
            for spec in &hooks.sim_modes {
                if spec.combat_action() && modes.is_spec_active(spec) {
                    if combat_api::is_builtin_index(spec.mod_index) {
                        builtin_combat.push(spec.mod_index);
                    } else if has_wasm_tick {
                        wasm_combat.push(spec.mod_index);
                    }
                }
            }
        }

        (wasm_acts, builtin_acts, wasm_combat, builtin_combat)
    };

    // 1. Run WASM `Action::Mod` and `kjk_combat_tick` hooks if any are present.
    if !wasm_actions.is_empty() || !active_wasm_combat_mods.is_empty() {
        let mut actors = ActorSnap::from_world(world, now);
        let mut objects = ObjectTargetSnap::from_world(world);
        let door_states = collect_door_states(world);
        if !wasm_actions.is_empty() {
            let extras: BTreeMap<Seat, u64> = wasm_actions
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
                &wasm_actions,
                &extras,
                &actors,
                &objects,
                door_states.as_deref(),
                now,
                false,
            );
            if !active_wasm_combat_mods.is_empty() {
                actors = ActorSnap::from_world(world, now);
                objects = ObjectTargetSnap::from_world(world);
            }
        }
        if !active_wasm_combat_mods.is_empty() {
            let (pazaak_busy, all_busy) = collect_pazaak_busy(world);
            if !all_busy {
                let level = world.resource::<Static>().0.clone();
                let book = Arc::clone(&world.resource::<RuleBookRes>().0);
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
                let moment = super::state::moment(world);
                let (cmds, told) = {
                    let hooks = world.resource::<Hooks>();
                    let scripts = world.resource::<super::scripts::Scripts>();
                    let settings = world.resource::<ModSettings>();
                    let weapon_sets = world.resource::<ModWeaponSets>();
                    let portal_neighbors = world.get_resource::<sim_world::PortalNeighborView>();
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
                    .with_pazaak_busy(pazaak_busy)
                    .with_portal_neighbors(portal_neighbors)
                    .at(moment);
                    for (key, hook) in hooks.combat_tick.keyed() {
                        if active_wasm_combat_mods
                            .iter()
                            .any(|&idx| u32::from(idx) == key.mod_index)
                        {
                            host.priority = key.priority;
                            hook.combat_tick(&ctx, &mut host);
                        }
                    }
                    (host.take_cmds(), std::mem::take(&mut host.cold))
                };
                world.insert_resource(components);
                world.insert_resource(mod_kv);
                told.tell(world);
                apply_sim_cmds(world, cmds, now, false);
            }
        }
    }

    // 2. Stage `ClassicStepView` for built-in ECS combat mode plugins.
    if !builtin_actions.is_empty() || !active_builtin_combat_modes.is_empty() {
        let (pazaak_busy, all_busy) = if active_builtin_combat_modes.is_empty() {
            (Vec::new(), false)
        } else {
            collect_pazaak_busy(world)
        };
        let used_door = !active_builtin_combat_modes.is_empty() && !all_busy && door_used(world);
        populate_classic_step_view(
            world,
            builtin_actions,
            active_builtin_combat_modes,
            used_door,
            pazaak_busy,
            all_busy,
        );
    }
}

/// Runs WASM `Action::Mod` hooks and stages built-in ECS combat mode actions
/// during a zero-dt paused step (`Stage::ModPausedActions`).
pub(crate) fn run_paused_mod_actions(world: &mut World, actions: &[(Seat, Action)], now: u64) {
    let (wasm_actions, builtin_actions) = {
        let hooks = world.resource::<Hooks>();
        let modes = world.resource::<super::modes::ActiveSimModes>();
        let items_provider = items_combat_provider(hooks, modes);
        let level = &world.resource::<Static>().0;
        let scripts = world.resource::<super::scripts::Scripts>();
        let inputs = &world.resource::<Inputs>().0;
        let has_wasm_action = !hooks.action.is_empty();

        let mut wasm_acts: Vec<(Seat, Action)> = Vec::new();
        let mut builtin_acts: Vec<ClassicInputAction> = Vec::new();

        for (seat, action) in actions {
            match action {
                Action::Mod {
                    mod_index,
                    tag,
                    payload,
                } => {
                    if hooks.pause_actions.is_empty()
                        || !hooks.action_passes_break(*mod_index, *tag)
                    {
                        continue;
                    }
                    if combat_api::is_builtin_index(*mod_index) {
                        if hooks
                            .sim_modes
                            .iter()
                            .any(|spec| spec.mod_index == *mod_index)
                        {
                            let extra = inputs.get(*seat).map_or(0, |cmd| cmd.extra);
                            builtin_acts.push(ClassicInputAction::Mod(ClassicModAction {
                                seat: *seat,
                                mod_index: *mod_index,
                                tag: *tag,
                                payload: payload.clone(),
                                mod_inputs: hooks.mod_inputs(u32::from(*mod_index), extra),
                                passes_break: true,
                            }));
                        }
                    } else if has_wasm_action {
                        wasm_acts.push((*seat, action.clone()));
                    }
                }
                Action::UseItem { who, item, target } => {
                    if let Some(mod_index) = items_provider
                        && let Some(kind) = combat_use_item_kind(level, &scripts.state, *item)
                    {
                        if combat_api::is_builtin_index(mod_index) {
                            let extra = inputs.get(*seat).map_or(0, |cmd| cmd.extra);
                            builtin_acts.push(ClassicInputAction::UseItem(ClassicUseItem {
                                seat: *seat,
                                mod_index,
                                kind,
                                actor: *who,
                                item_id: *item,
                                target: *target,
                                mod_inputs: hooks.mod_inputs(u32::from(mod_index), extra),
                            }));
                        } else if has_wasm_action
                            && !hooks.pause_actions.is_empty()
                            && hooks.action_passes_break(
                                mod_index,
                                sim_core::hooks::sim_v7::use_consumable_action::TAG,
                            )
                        {
                            wasm_acts.push((
                                *seat,
                                translate_wasm_use_item(mod_index, kind, *who, *item, *target),
                            ));
                        }
                    }
                }
                _ => {}
            }
        }
        (wasm_acts, builtin_acts)
    };

    if !wasm_actions.is_empty() {
        let actors = ActorSnap::from_world(world, now);
        let objects = ObjectTargetSnap::from_world(world);
        let door_states = collect_door_states(world);
        let extras: BTreeMap<Seat, u64> = wasm_actions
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
            &wasm_actions,
            &extras,
            &actors,
            &objects,
            door_states.as_deref(),
            now,
            true,
        );
    }

    if !builtin_actions.is_empty() {
        populate_classic_step_view(world, builtin_actions, Vec::new(), false, Vec::new(), false);
    }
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
    let mut stores = Stores::taken_from(world);

    let moment = super::state::moment(world);
    let (cmds, told, requests, pending_applied, pending_removed, pending_next_effect) = {
        let world = &*world;
        let reader = Reader::new(vec![world]);
        let scripts = world.resource::<super::scripts::Scripts>();
        let hooks = world.resource::<Hooks>();
        let settings = world.resource::<ModSettings>();
        let weapon_sets = world.resource::<ModWeaponSets>();
        let mut applied_out = Vec::new();
        let mut removed_out = Vec::new();
        let mut next_effect = scripts.state.next_effect;
        let portal_neighbors = world.get_resource::<sim_world::PortalNeighborView>();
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
            &mut stores.components,
            &mut stores.kv,
        )
        .with_portal_neighbors(portal_neighbors)
        .with_campaign(&reader, std::mem::take(&mut stores.requests))
        .at(moment);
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
            let slice = &payload[..payload.len().min(sim_core::hooks::MAX_MOD_ACTION_PAYLOAD)];
            let mut caller = sim_core::hooks::ActionCtx::encode_caller(seat.0, host.is_paused());
            // The player's game sends such an action only from the right seat, but the host
            // believes nobody.
            let mut with_seat = Vec::new();
            let slice = match hooks.action_channels.get(&(*mod_index, *tag)) {
                Some(channel) => {
                    let sits = super::craft_seats::seat_with(world, SimId(actor.0), channel);
                    let Some(sits) = sits else { continue };
                    caller |= sim_core::hooks::ActionCtx::CALLER_IN_CRAFT;
                    with_seat.extend(slice);
                    with_seat.extend(sits.encode());
                    &with_seat[..]
                }
                None => slice,
            };
            let ctx = sim_core::hooks::ActionCtx {
                now_ms: now,
                inputs: hooks.mod_inputs(u32::from(*mod_index), extra),
                actor: actor.0,
                target: target_id,
                tag: *tag,
                payload_len: slice.len() as u16,
                reserved: caller,
            };
            host.caller_seat = Some(*seat);
            for (key, hook) in hooks.action.keyed() {
                if key.mod_index == u32::from(*mod_index) {
                    host.priority = key.priority;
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
            }
            host.caller_seat = None;
        }
        let told = std::mem::take(&mut host.cold);
        (
            host.take_cmds(),
            told,
            std::mem::take(&mut host.requests),
            applied_out,
            removed_out,
            next_effect,
        )
    };
    stores.requests = requests;
    stores.put_back(world);
    let mut scripts = world.resource_mut::<super::scripts::Scripts>();
    scripts.state.next_effect = pending_next_effect;
    let base_applied = scripts.state.applied.len() as u32;
    scripts.state.applied.extend(pending_applied);
    for (who, id, rel_after) in pending_removed {
        scripts
            .state
            .removed
            .push((who, id, base_applied + rel_after));
    }
    told.tell(world);
    apply_sim_cmds(world, cmds, now, paused);
}
