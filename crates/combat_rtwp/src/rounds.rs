//! The round clock (spec section 1.1).
//!
//! Each character in classic combat runs its own 3-second round. When a
//! round begins, the module takes the front action of the queue and rolls
//! every attack of the round at once. The blows then land at their hit
//! moments, spread over the first 1.5 seconds. Two characters who fight
//! each other in melee start their rounds 1.5 seconds apart, so their
//! swings alternate.

use mod_abi::NO_ID;
use mod_abi::sim_v7::{
    ConsumableEntry, SimActorSummary, SimCmdDealCombatBlow, actor_flags, blow_flags, cc_flags,
    combatant_flags, consumable_kind, exchange_flags, feedback_kind, relation, sim_cmd,
};
use sim_core::hooks::ValidatedSimCmd;
use sim_core::math::DetFloat as _;

use crate::ai_bridge;
use crate::autopause::{self, Pending, Triggers};
use crate::cmd;
use crate::d20::{self, Mitigation, RoundInput, Side, outcome};
use crate::feats;
use crate::host::Host;
use crate::state::{
    self, ActorState, Blow, MOST_BLOWS, PendingItem, Slot, blow_bits, flags, kind, slot_flags,
};

/// Crowd-control bits that cancel a pending item use or grenade throw before its threshold.
const ITEM_CANCEL_CC: u32 = HELPLESS | cc_flags::FEAR;

/// A character who is stunned, paralyzed, asleep, knocked down, held or
/// choked starts no round.
const HELPLESS: u32 = cc_flags::STUNNED
    | cc_flags::PARALYZED
    | cc_flags::SLEEP
    | cc_flags::FLOORED
    | cc_flags::GRIPPED
    | cc_flags::CHOKE
    | cc_flags::WHIRLWIND;

/// What one step of the combat tick knows besides the characters.
pub struct Cx {
    pub now: u64,
    pub game: u8,
    pub difficulty: u8,
    pub party_pct: u16,
    pub enemy_pct: u16,
    pub in_combat: bool,
    /// The host's conversation counter (`CombatStepCtx::conversations`).
    pub conversations: u32,
    pub triggers: Triggers,
    pub auto_requeue: bool,
    pub full_log: bool,
    /// Base constant (`0` or `10`) for Critical Strike / Sniper Shot Stun DC.
    pub crit_stun_dc_base: i32,
    /// Whether the words "Dodged", "Parried", "Immune" and "Deflected" float
    /// over the target of a blow. K1 floats none of them, so the option is
    /// off unless the player turns it on (`outcome_words`).
    pub outcome_words: bool,
}

/// Runs one step of the character `id` with the side bits `side`.
/// `others` lists every character of the area with its side bits.
pub fn tick_actor(
    host: &mut Host<'_>,
    cx: &Cx,
    id: u32,
    side: u16,
    others: &[(u32, u16)],
    pause: &mut Pending,
) {
    let Some(before) = state::load_actor(host, id) else {
        return;
    };
    let Some(mut summary) = host.summary(id) else {
        return;
    };
    let mut st = before;
    if side & combatant_flags::IGNORE_PARTY != 0 {
        let party = |target| {
            others
                .iter()
                .any(|&(who, flags)| who == target && flags & combatant_flags::PARTY != 0)
        };
        if party(st.target) {
            cmd::stop(host, id);
            cmd::cancel_item_exchange(host, id);
            cmd::set_target(host, id, NO_ID);
            st = ActorState::new(cx.game);
            state::store_actor(host, id, &st, Some(&before));
            return;
        }
        if party(summary.target_id) {
            cmd::set_target(host, id, st.target);
            summary.target_id = st.target;
        }
    }
    step(host, cx, id, side, &summary, others, &mut st, pause);
    state::store_actor(host, id, &st, Some(&before));
}

#[allow(clippy::too_many_arguments)]
fn step(
    host: &mut Host<'_>,
    cx: &Cx,
    id: u32,
    side: u16,
    me: &SimActorSummary,
    others: &[(u32, u16)],
    st: &mut ActorState,
    pause: &mut Pending,
) {
    let party = side & combatant_flags::PARTY != 0;
    let player = side & combatant_flags::PLAYER_CONTROLLED != 0;
    st.set(flags::RESUMED_NOW, false);

    if let Some(pending) = st.pending_item {
        if me.life != 0 || me.cc_flags & ITEM_CANCEL_CC != 0 {
            st.pending_item = None;
            cmd::cancel_item_exchange(host, id);
        } else if cx.now >= pending.due_ms {
            st.pending_item = None;
            if pending.item_kind == consumable_kind::GRENADE {
                cmd::lob_grenade(
                    host,
                    id,
                    pending.target,
                    pending.at(),
                    pending.item_id,
                    pending.spell_row,
                );
            } else {
                cmd::apply_item_use(
                    host,
                    id,
                    pending.target,
                    pending.item_id,
                    pending.spell_row,
                    false,
                );
            }
        }
    }

    // Trigger 2: Party Member Downed / Dead.
    if me.life != 0 {
        if party && !st.has(flags::DOWN_SEEN) {
            st.set(flags::DOWN_SEEN, true);
            if cx.triggers.party_down {
                pause.raise(autopause::PARTY_DOWN);
            }
        }
        st.clear_queue();
        st.set(
            flags::IN_ROUND | flags::FORCE_JUMP_PENDING | flags::TARGET_ALIVE,
            false,
        );
        st.blows_len = 0;
        return;
    }
    st.set(flags::DOWN_SEEN, false);

    // Trigger 7: Party Member Injured (<= 25% HP).
    if party {
        if injured(me) {
            if !st.has(flags::INJURED_SEEN) {
                st.set(flags::INJURED_SEEN, true);
                if cx.triggers.party_injured {
                    pause.raise(autopause::PARTY_INJURED);
                }
            }
        } else {
            st.set(flags::INJURED_SEEN, false);
        }
    }

    // Trigger 5: Target Defeated / New Target.
    if party {
        if st.target != NO_ID {
            if living_foe(host, id, st.target) {
                st.set(flags::TARGET_ALIVE, true);
            } else {
                let actually_defeated = host.summary(st.target).is_none_or(|s| s.life != 0);
                if st.has(flags::TARGET_ALIVE) {
                    st.set(flags::TARGET_ALIVE, false);
                    if actually_defeated && cx.triggers.target_defeated {
                        pause.raise(autopause::TARGET_DEFEATED);
                    }
                }
            }
        } else {
            st.set(flags::TARGET_ALIVE, false);
        }
    }

    // Trigger 1, Enemy Sighted, is one check for the whole party after
    // every character's step (`sighted::tick`).

    // A move goes at once, also in the middle of a round. The character
    // walks away, so the blows of its round that have not landed are lost.
    // A move the script ordered to an object whose point the game has not
    // given yet is left to the game's own walk.
    if st.front().is_some_and(|slot| slot.kind == kind::MOVE) {
        let slot = st.pop().unwrap_or(Slot::default());
        if slot.has_point() {
            let run = slot.flags & slot_flags::WALK == 0;
            cmd::walk_to(host, id, slot.point_m(), slot.range_m(), run);
            st.start_nav();
        }
        st.set(flags::FORCE_JUMP_PENDING, false);
        st.blows_len = 0;
        if st.pending_item.take().is_some() {
            cmd::cancel_item_exchange(host, id);
        }
        return;
    }
    let moving = me.actor_flags & actor_flags::MOVING != 0;
    let manual_move = me.actor_flags & actor_flags::MANUAL_MOVE != 0;
    crate::queue::follow_nav(st, moving, host.rules().nav_patience);
    // The player walking the leader by hand (WASD / stick) empties its queue.
    // Passive velocity, knockback, or post-stop momentum never cancels it.
    if player
        && manual_move
        && (st.queue_len > 0 || st.has(flags::AUTO_ATTACK) || st.pending_item.is_some())
    {
        st.clear_queue();
        st.set(flags::AUTO_ATTACK | flags::FORCE_JUMP_PENDING, false);
        st.set(flags::MOVE_CANCELLED, true);
        if st.pending_item.take().is_some() {
            cmd::cancel_item_exchange(host, id);
        }
        if st.has(flags::NAV) {
            cmd::stop(host, id);
            st.set(flags::NAV | flags::MOVED, false);
        }
    }
    // The player restrict mode (the envirosuit on K1's Manaan sea floor, the
    // space suit on the Leviathan and TSL's Peragus asteroid walk). Both
    // games give the party no attack, no Force power, no feat and no item
    // then, so the character drops its queue and stops attacking. A move
    // still goes, above.
    if me.actor_flags & actor_flags::RESTRICTED != 0 {
        if st.has(flags::NAV) && st.has(flags::AUTO_ATTACK) {
            cmd::stop(host, id);
            st.set(flags::NAV | flags::MOVED, false);
        }
        if st.pending_item.take().is_some() {
            cmd::cancel_item_exchange(host, id);
        }
        st.clear_queue();
        st.set(
            flags::AUTO_ATTACK | flags::IN_ROUND | flags::FORCE_JUMP_PENDING,
            false,
        );
        st.blows_len = 0;
        return;
    }
    use_free_item(host, cx.now, id, st);

    let round_ms = host.rules().round_ms;
    if st.has(flags::IN_ROUND) {
        // A conversation started since this round began: drop unlanded blows
        // and end the round cleanly so pre-conversation blows never deal
        // damage after the conversation ends (case 5).
        if st.round_conversations != cx.conversations as u16 {
            for blow in &mut st.blows[..usize::from(st.blows_len)] {
                *blow = Blow::default();
            }
            st.blows_len = 0;
            if st.pending_item.take().is_some() {
                cmd::cancel_item_exchange(host, id);
            }
            st.set(
                flags::IN_ROUND | flags::FREE_ITEM_USED | flags::FROM_SCRIPT,
                false,
            );
            st.round_kind = kind::NONE;
            st.round_feat = 0;
            st.round_target = NO_ID;
            st.next_round_ms = cx.now;
            return;
        }
        deliver(host, cx, id, side, me, st, pause);
        // If a weapon attack round's target has already fallen and all blows
        // are cleared, end the round early so the fighter does not freeze for
        // the remaining 1.5-2.5 s before retargeting or sheathing weapons.
        let target_gone = matches!(st.round_kind, kind::ATTACK | kind::FEAT)
            && st.blows_len == 0
            && !valid_attack_target(host, id, st.round_target);
        if cx.now < st.round_start_ms + round_ms && !target_gone {
            return;
        }
        end_round(host, cx, id, side, me, st, pause);
        if target_gone {
            st.next_round_ms = st.next_round_ms.min(cx.now + 250);
        }
        use_free_item(host, cx.now, id, st);
    }
    if cx.now < st.next_round_ms || me.cc_flags & HELPLESS != 0 {
        return;
    }
    start_round(host, cx, id, side, me, others, st);
}

/// Triggers an animated action-bar or combat-round consumable use for `actor`,
/// staging grenades and consumables until their K1 `AIActionItemCastSpell`
/// release or impact threshold.
pub(crate) fn trigger_consumable(
    host: &mut Host<'_>,
    now: u64,
    actor: u32,
    target: u32,
    item: ConsumableEntry,
    st: &mut ActorState,
) -> i32 {
    if item.kind == consumable_kind::GRENADE {
        let rules = *host.rules();
        let dist_cm = host.distance_cm(actor, target).unwrap_or(i32::MAX);
        let close = dist_cm < rules.grenade_near_range_cm;
        let release_ms = if close {
            rules.grenade_near_release_ms
        } else {
            rules.grenade_far_release_ms
        };
        let duration_ms = rules.item_inject_duration_ms;
        return match cmd::start_grenade_throw(
            host,
            actor,
            target,
            item.item_id,
            item.spell_row,
            release_ms as u16,
            duration_ms as u16,
            close,
        ) {
            crate::host::ItemUseStatus::Started => {
                let target_pos_m = host.summary(target).map_or([0.0; 3], |s| s.pos_m);
                st.pending_item = Some(PendingItem {
                    due_ms: now + release_ms,
                    target,
                    item_id: item.item_id,
                    spell_row: item.spell_row,
                    item_kind: item.kind,
                    at_bits: target_pos_m.map(f32::to_bits),
                });
                0
            }
            #[cfg(feature = "mock-host")]
            crate::host::ItemUseStatus::Applied => 0,
            crate::host::ItemUseStatus::Exhausted => 0,
            crate::host::ItemUseStatus::Refused(code) => code,
        };
    }
    let rules = *host.rules();
    let is_shield = item.kind == consumable_kind::SHIELD;
    let (impact_ms, duration_ms) = if is_shield {
        (rules.item_shield_impact_ms, rules.item_shield_duration_ms)
    } else {
        (rules.item_inject_impact_ms, rules.item_inject_duration_ms)
    };
    match cmd::start_item_use(
        host,
        actor,
        target,
        item.item_id,
        item.spell_row,
        impact_ms as u16,
        duration_ms as u16,
    ) {
        crate::host::ItemUseStatus::Started => {
            st.pending_item = Some(PendingItem {
                due_ms: now + impact_ms,
                target,
                item_id: item.item_id,
                spell_row: item.spell_row,
                item_kind: item.kind,
                at_bits: [0; 3],
            });
            0
        }
        #[cfg(feature = "mock-host")]
        crate::host::ItemUseStatus::Applied => 0,
        crate::host::ItemUseStatus::Exhausted => 0,
        crate::host::ItemUseStatus::Refused(code) => code,
    }
}

/// Applies an inventory-screen free item immediately without playing an
/// animation, matching KOTOR 1's `CSWSCreature::InstantUseItem`.
pub(crate) fn trigger_instant_consumable(
    host: &mut Host<'_>,
    now: u64,
    actor: u32,
    target: u32,
    item: ConsumableEntry,
    st: &mut ActorState,
) -> i32 {
    if item.kind == consumable_kind::GRENADE {
        return trigger_consumable(host, now, actor, target, item, st);
    }
    cmd::apply_item_use(host, actor, target, item.item_id, item.spell_row, true)
}

/// Uses an item from the inventory screen at once, if the character has
/// not used one in this round yet. Otherwise the item waits for the next
/// round.
fn use_free_item(host: &mut Host<'_>, now: u64, id: u32, st: &mut ActorState) {
    let Some(slot) = st.front() else {
        return;
    };
    if slot.kind != kind::ITEM
        || slot.flags & slot_flags::FREE == 0
        || st.has(flags::FREE_ITEM_USED)
    {
        return;
    }
    st.pop();
    let target = if slot.target == NO_ID {
        id
    } else {
        slot.target
    };
    if let Some(item) = host.find_consumable(id, slot.row as u8, slot.item_id) {
        trigger_instant_consumable(host, now, id, target, item, st);
        st.set(flags::FREE_ITEM_USED, true);
    } else {
        cmd::log_status(
            host,
            id,
            target,
            cmd::log_key::ITEM_MISSING,
            [slot.item_id as i32, i32::from(slot.row), 0, 0, 0, 0],
        );
    }
}

/// Deals every blow whose hit moment has come. If the round's target has
/// already fallen, drops remaining unlanded blows so dead targets never
/// receive ghost feedback or combat log spam.
#[allow(clippy::too_many_arguments)]
fn deliver(
    host: &mut Host<'_>,
    cx: &Cx,
    id: u32,
    side: u16,
    me: &SimActorSummary,
    st: &mut ActorState,
    pause: &mut Pending,
) {
    if st.blows_len == 0 {
        return;
    }
    let foe_alive = valid_attack_target(host, id, st.round_target);
    let target_is_object = is_object_target(host, st.round_target);
    let elapsed = cx.now.saturating_sub(st.round_start_ms);
    let round_feat = feats::decode_feat(st.round_feat);
    let party = side & combatant_flags::PARTY != 0;
    let mut kept = 0;
    let mut deferred_reflects = [Blow::default(); MOST_BLOWS];
    let mut deferred_len = 0usize;
    for i in 0..usize::from(st.blows_len) {
        let blow = st.blows[i];
        let is_reflect_impact = blow.flags & blow_bits::REFLECT_IMPACT != 0;
        if !is_reflect_impact && !foe_alive {
            continue;
        }
        if u64::from(blow.due_ms) <= elapsed {
            if is_reflect_impact {
                deal_reflected_impact(host, id, me, st.round_target, &blow);
            } else if blow.outcome == outcome::DEFLECTED && blow.flags & blow_bits::REFLECTED != 0 {
                if let Some(delayed) = deal_deflect(host, cx, id, me, st.round_target, &blow)
                    && deferred_len < MOST_BLOWS
                {
                    deferred_reflects[deferred_len] = delayed;
                    deferred_len += 1;
                }
            } else {
                let ineffective = deal(host, cx, id, me, st.round_target, round_feat, &blow);
                // Trigger 6: Weapon Ineffective. It pauses once for each target,
                // not on every blow that the target shrugs off.
                if ineffective && !target_is_object && party && !st.has(flags::INEFFECTIVE_SEEN) {
                    st.set(flags::INEFFECTIVE_SEEN, true);
                    if cx.triggers.weapon_ineffective {
                        pause.raise(autopause::WEAPON_INEFFECTIVE);
                    }
                }
            }
        } else {
            st.blows[kept] = blow;
            kept += 1;
        }
    }
    for &delayed in &deferred_reflects[..deferred_len] {
        if kept < MOST_BLOWS {
            st.blows[kept] = delayed;
            kept += 1;
        }
    }
    for blow in &mut st.blows[kept..] {
        *blow = Blow::default();
    }
    st.blows_len = kept as u8;
}

/// Resolves the deflection half of a reflected blaster bolt on `target` (the
/// Jedi) and returns a delayed `REFLECT_IMPACT` blow timed to land on `id`
/// (the shooter) once the reflected bolt completes its return flight.
fn deal_deflect(
    host: &mut Host<'_>,
    cx: &Cx,
    id: u32,
    me: &SimActorSummary,
    target: u32,
    blow: &Blow,
) -> Option<Blow> {
    let delivery = if blow.hand == 0 {
        me.main_delivery
    } else {
        me.off_delivery
    };
    let deflect_total = i32::from(blow.shield_drain);
    let attack_total = i32::from(blow.d20) + i32::from(blow.roll_bonus);
    host.emit(ValidatedSimCmd::DealCombatBlow(SimCmdDealCombatBlow {
        kind: sim_cmd::DEAL_COMBAT_BLOW,
        flags: blow_flags::WEAPON_LIKE | blow_flags::MITIGATED,
        attacker: id,
        target,
        damage: 0,
        roll_bonus: blow.roll_bonus,
        target_dc: i16::from(blow.defense),
        damage_type: blow.damage_type,
        outcome: outcome::DEFLECTED,
        delivery,
        roll_d20: blow.d20,
        ..SimCmdDealCombatBlow::default()
    }));
    if cx.outcome_words {
        cmd::feedback(host, target, feedback_kind::DEFLECT, 0);
    }
    let (reflected_damage, shield_drain) = reflected_hit(host, cx, id, me, blow);
    cmd::log_deflect(
        host,
        id,
        target,
        deflect_total,
        attack_total,
        true,
        reflected_damage,
    );
    let dist_cm = host.distance_cm(id, target).unwrap_or(800).max(0) as u32;
    // Matches `combat_fx.rs`: `flight_ms = (dist_m / 36.0 * 1000.0).clamp(60, 450)`.
    let return_ms = (dist_cm.saturating_mul(10) / 36).clamp(60, 450) as u16;
    let round_cap = host
        .rules()
        .round_ms
        .saturating_sub(50)
        .min(u64::from(u16::MAX)) as u16;
    Some(Blow {
        due_ms: blow.due_ms.saturating_add(return_ms).min(round_cap),
        hand: blow.hand,
        outcome: outcome::HIT,
        flags: blow_bits::REFLECT_IMPACT,
        damage: reflected_damage.clamp(0, i32::from(i16::MAX)) as i16,
        shield_drain,
        damage_type: blow.damage_type,
        ..Blow::default()
    })
}

/// Delivers a reflected blaster bolt's impact on the original shooter `id`
/// once the return bolt arrives.
fn deal_reflected_impact(
    host: &mut Host<'_>,
    id: u32,
    me: &SimActorSummary,
    deflector: u32,
    blow: &Blow,
) {
    if me.life != 0 {
        return;
    }
    let delivery = if blow.hand == 0 {
        me.main_delivery
    } else {
        me.off_delivery
    };
    let reflected_damage = i32::from(blow.damage);
    host.emit(ValidatedSimCmd::DealCombatBlow(SimCmdDealCombatBlow {
        kind: sim_cmd::DEAL_COMBAT_BLOW,
        flags: blow_flags::WEAPON_LIKE
            | blow_flags::TRIGGERS_SHIELDS
            | blow_flags::STAGES_DEATH
            | blow_flags::MITIGATED,
        attacker: deflector,
        target: id,
        damage: reflected_damage,
        roll_bonus: 0,
        target_dc: 0,
        damage_type: blow.damage_type,
        outcome: outcome::HIT,
        delivery,
        roll_d20: 20,
        shield_drain: blow.shield_drain,
        ..SimCmdDealCombatBlow::default()
    }));
    if reflected_damage > 0 {
        cmd::feedback(host, id, feedback_kind::STRREF, reflected_damage);
        cmd::log_damage(
            host,
            deflector,
            id,
            cmd::log_key::REFLECT_DAMAGE,
            reflected_damage,
            false,
            false,
        );
    }
}

/// Deals one rolled blow, emits detailed KOTOR combat log entries, and
/// resolves BBD reflection and Stun / Knockback Fortitude saves. Returns
/// whether the blow landed and dealt no damage at all (Weapon Ineffective).
fn deal(
    host: &mut Host<'_>,
    cx: &Cx,
    id: u32,
    me: &SimActorSummary,
    target: u32,
    round_feat: Option<feats::Feat>,
    blow: &Blow,
) -> bool {
    let delivery = if blow.hand == 0 {
        me.main_delivery
    } else {
        me.off_delivery
    };

    // Blaster Bolt Deflection & Reflection.
    if blow.outcome == outcome::DEFLECTED {
        let reflected = blow.flags & blow_bits::REFLECTED != 0;
        let deflect_total = i32::from(blow.shield_drain);
        let attack_total = i32::from(blow.d20) + i32::from(blow.roll_bonus);
        host.emit(ValidatedSimCmd::DealCombatBlow(SimCmdDealCombatBlow {
            kind: sim_cmd::DEAL_COMBAT_BLOW,
            flags: blow_flags::WEAPON_LIKE | blow_flags::MITIGATED,
            attacker: id,
            target,
            damage: 0,
            roll_bonus: blow.roll_bonus,
            target_dc: i16::from(blow.defense),
            damage_type: blow.damage_type,
            outcome: outcome::DEFLECTED,
            delivery,
            roll_d20: blow.d20,
            ..SimCmdDealCombatBlow::default()
        }));
        if cx.outcome_words {
            cmd::feedback(host, target, feedback_kind::DEFLECT, 0);
        }
        let (reflected_damage, shield_drain) = if reflected {
            reflected_hit(host, cx, id, me, blow)
        } else {
            (0, 0)
        };
        cmd::log_deflect(
            host,
            id,
            target,
            deflect_total,
            attack_total,
            reflected,
            reflected_damage,
        );
        if reflected {
            host.emit(ValidatedSimCmd::DealCombatBlow(SimCmdDealCombatBlow {
                kind: sim_cmd::DEAL_COMBAT_BLOW,
                flags: blow_flags::WEAPON_LIKE
                    | blow_flags::TRIGGERS_SHIELDS
                    | blow_flags::STAGES_DEATH
                    | blow_flags::MITIGATED,
                attacker: target,
                target: id,
                damage: reflected_damage,
                roll_bonus: 0,
                target_dc: 0,
                damage_type: blow.damage_type,
                outcome: outcome::HIT,
                delivery,
                roll_d20: 20,
                shield_drain,
                ..SimCmdDealCombatBlow::default()
            }));
            if reflected_damage > 0 {
                cmd::feedback(host, id, feedback_kind::STRREF, reflected_damage);
                cmd::log_damage(
                    host,
                    target,
                    id,
                    cmd::log_key::REFLECT_DAMAGE,
                    reflected_damage,
                    false,
                    false,
                );
            }
        }
        return false;
    }

    const BLOW_FLAG_FIRST_ATTACK: u16 = 1 << 7;
    const BLOW_FLAG_OFF_HAND: u16 = 1 << 8;
    let is_crit = blow.flags & blow_bits::CRIT != 0;
    let is_sneak = blow.flags & blow_bits::SNEAK != 0;
    let is_ineffective = blow.flags & blow_bits::INEFFECTIVE != 0;
    let mut flags = blow_flags::WEAPON_LIKE
        | blow_flags::TRIGGERS_SHIELDS
        | blow_flags::STAGES_DEATH
        | blow_flags::MITIGATED;
    if is_crit {
        flags |= blow_flags::CRIT_CONFIRMED;
    }
    if is_sneak {
        flags |= blow_flags::SNEAK_APPLIED;
    }
    if blow.flags & blow_bits::FIRST_ATTACK != 0 {
        flags |= BLOW_FLAG_FIRST_ATTACK;
    }
    if blow.hand == 1 {
        flags |= BLOW_FLAG_OFF_HAND;
    }
    let damage = i32::from(blow.damage).min(host.rules().max_blow);
    host.emit(ValidatedSimCmd::DealCombatBlow(SimCmdDealCombatBlow {
        kind: sim_cmd::DEAL_COMBAT_BLOW,
        flags,
        attacker: id,
        target,
        damage,
        roll_bonus: blow.roll_bonus,
        target_dc: i16::from(blow.defense),
        damage_type: blow.damage_type,
        outcome: blow.outcome,
        delivery,
        roll_d20: blow.d20,
        shield_drain: blow.shield_drain,
        ..SimCmdDealCombatBlow::default()
    }));
    let landed = matches!(
        blow.outcome,
        outcome::HIT | outcome::CRITICAL | outcome::AUTOMATIC
    );

    // K1 floats no word for the outcome of a blow. The engine's view floats
    // "miss" over the target when the player's own melee attack fails, as
    // K1 does (`floaty_view`), so the mod sends no miss. The words
    // "Dodged", "Parried" and "Immune" are a kjk extra that floats only
    // with the option `outcome_words` on.
    let shown = if !cx.outcome_words {
        None
    } else if landed && is_ineffective {
        Some(feedback_kind::IMMUNITY)
    } else {
        match blow.outcome {
            outcome::DODGED => Some(feedback_kind::DODGED),
            outcome::PARRIED => Some(feedback_kind::PARRY),
            _ => None,
        }
    };
    if let Some(shown) = shown {
        cmd::feedback(host, target, shown, damage);
    }

    // Detailed KOTOR combat log.
    if landed || cx.full_log {
        cmd::log_attack(
            host,
            id,
            target,
            [
                i32::from(blow.d20),
                i32::from(blow.roll_bonus),
                i32::from(blow.defense),
                i32::from(landed),
                damage,
                i32::from(is_crit),
            ],
        );
    }
    if landed && is_crit {
        cmd::log_damage(
            host,
            id,
            target,
            cmd::log_key::CRIT_DAMAGE,
            damage,
            true,
            is_sneak,
        );
    } else if landed && is_sneak {
        cmd::log_damage(
            host,
            id,
            target,
            cmd::log_key::SNEAK_DAMAGE,
            damage,
            false,
            true,
        );
    }
    if landed && blow.shield_drain > 0 {
        let remaining = host
            .sheet(target)
            .map_or(0, |s| i32::from(s.shield_remaining))
            .saturating_sub(i32::from(blow.shield_drain))
            .max(0);
        cmd::log_shield(host, id, target, i32::from(blow.shield_drain), remaining);
    }

    if landed && is_ineffective {
        cmd::log_status(host, id, target, cmd::log_key::INEFFECTIVE, [0; 6]);
    }

    // Critical Strike / Sniper Shot 6.0 s Stun Fortitude save (on first
    // main-hand landed hit, not only crits!). Never applies to doors/placeables.
    let target_is_object = is_object_target(host, target);
    if landed
        && !target_is_object
        && blow.flags & blow_bits::STUN != 0
        && let (Some(att_sheet), Some(tgt_sheet)) = (host.sheet(id), host.sheet(target))
    {
        let is_ranged = round_feat.is_some_and(|f| f.ranged);
        if let Some(save) = d20::roll_crit_stun_save(
            host,
            &att_sheet,
            target,
            &tgt_sheet,
            is_ranged,
            cx.crit_stun_dc_base,
        ) {
            cmd::log_save(
                host,
                id,
                target,
                cmd::log_key::SAVE_STUN,
                save.d20,
                save.bonus,
                save.dc,
                save.saved,
            );
            if save.saved {
                cmd::feedback(host, target, feedback_kind::SAVED, 0);
            } else {
                cmd::stun(host, target, host.rules().stun_ms);
            }
        }
    }

    // TSL Power Attack / Power Blast Knockback Fortitude save (on first
    // main-hand critical hit). Never applies to doors/placeables.
    if landed
        && !target_is_object
        && blow.flags & blow_bits::KNOCKBACK != 0
        && let (Some(att_sheet), Some(tgt_sheet)) = (host.sheet(id), host.sheet(target))
    {
        let is_ranged = round_feat.is_some_and(|f| f.ranged);
        if let Some(save) = d20::roll_power_knockback_save(host, &att_sheet, &tgt_sheet, is_ranged)
        {
            cmd::log_save(
                host,
                id,
                target,
                cmd::log_key::SAVE_KNOCKBACK,
                save.d20,
                save.bonus,
                save.dc,
                save.saved,
            );
            if save.saved {
                cmd::feedback(host, target, feedback_kind::SAVED, 0);
            } else {
                cmd::knockdown(host, target, host.rules().knockdown_ms);
            }
        }
    }
    landed && is_ineffective
}

/// The damage that a reflected blaster bolt deals to its shooter `id`, and
/// what it drains from the shooter's energy shield. The shooter's
/// immunities, shield, toughness and resistances apply, and the difficulty
/// scales the damage when the shooter is a party member.
fn reflected_hit(
    host: &Host<'_>,
    cx: &Cx,
    id: u32,
    me: &SimActorSummary,
    blow: &Blow,
) -> (i32, u16) {
    let Some(sheet) = host.sheet(id) else {
        return (0, 0);
    };
    let shooter = Side {
        id,
        summary: me,
        sheet: &sheet,
    };
    let mut mitigation = Mitigation::of(host, &shooter, cx.game, damage_pct(cx, me));
    let (damage, drain) = mitigation.apply(i32::from(blow.damage), blow.damage_type);
    (
        mitigation.scaled(damage).min(host.rules().max_blow),
        drain.clamp(0, i32::from(u16::MAX)) as u16,
    )
}

/// The difficulty's damage multiplier, in percent, for damage that `who`
/// takes: the party's or the enemies'.
fn damage_pct(cx: &Cx, who: &SimActorSummary) -> u16 {
    if who.actor_flags & actor_flags::IN_PARTY != 0 {
        cx.party_pct
    } else {
        cx.enemy_pct
    }
}

/// Whether the character has at most 25% of its vitality left and is still
/// standing (autopause trigger 7, Party Member Injured).
pub fn injured(summary: &SimActorSummary) -> bool {
    summary.max_hp > 0 && summary.hp > 0 && i64::from(summary.hp) * 4 <= i64::from(summary.max_hp)
}

/// Ends the round that began at `round_start_ms`. The character's next
/// round may begin 3 seconds after this one began.
#[allow(clippy::too_many_arguments)]
fn end_round(
    host: &mut Host<'_>,
    cx: &Cx,
    id: u32,
    side: u16,
    me: &SimActorSummary,
    st: &mut ActorState,
    pause: &mut Pending,
) {
    let player = side & combatant_flags::PLAYER_CONTROLLED != 0;
    st.set(flags::IN_ROUND, false);
    st.set(flags::FREE_ITEM_USED, false);
    st.blows_len = 0;
    st.round_feat = 0;
    st.rounds = st.rounds.wrapping_add(1);
    st.next_round_ms = st.round_start_ms + host.rules().round_ms;
    if st.has(flags::FROM_SCRIPT) {
        // An attack from the script goes on until its target falls. Every
        // other action from the script lasts one round.
        let target_down = host.summary(st.round_target).is_none_or(|s| s.life != 0);
        if st.round_kind != kind::ATTACK || target_down {
            ai_bridge::completed(host, id, st.round_kind, st.round_target);
            st.set(flags::FROM_SCRIPT, false);
        }
    }
    let party = side & combatant_flags::PARTY != 0;
    if !player && !(party && st.has_player_queue()) {
        ai_bridge::end_round(host, id);
    }
    // Trigger 3: End of Combat Round (also works in arena/non-module levels).
    let in_fight = cx.in_combat || me.combat_until_ms > cx.now;
    if player && party && in_fight && cx.triggers.round_end {
        pause.raise(autopause::ROUND_END);
    }
}

/// Whether `target` is a living foe of `id`.
fn living_foe(host: &Host<'_>, id: u32, target: u32) -> bool {
    target != NO_ID
        && target != id
        && host.summary(target).is_some_and(|s| s.life == 0)
        && host.relation(id, target) == relation::HOSTILE
}

/// Whether `target` is an intact bashable door or attackable placeable.
fn bashable_object(host: &Host<'_>, target: u32) -> bool {
    target != NO_ID
        && host
            .summary(target)
            .is_some_and(|s| s.life == 0 && s.actor_flags & actor_flags::OBJECT_TARGET != 0)
}

/// Whether `target` is a non-creature door or placeable (intact or broken).
fn is_object_target(host: &Host<'_>, target: u32) -> bool {
    target != NO_ID
        && host
            .summary(target)
            .is_some_and(|s| s.actor_flags & actor_flags::OBJECT_TARGET != 0)
}

/// Whether `target` is a valid weapon attack target for `id`: either a living
/// hostile creature or an intact bashable door / attackable placeable.
pub(crate) fn valid_attack_target(host: &Host<'_>, id: u32, target: u32) -> bool {
    living_foe(host, id, target) || bashable_object(host, target)
}

/// Whether `target` is a party member in the player restrict mode (the
/// envirosuit on K1's Manaan sea floor, the space suit on the Leviathan and
/// TSL's Peragus asteroid walk). KOTOR's generic AI (`k_ai_master`) reads
/// `GetPlayerRestrictMode` and leaves the party alone then: a Firaxa shark
/// walks its waypoints past the suited player. Only an attack that a
/// creature's own script orders still goes on.
fn suited(host: &Host<'_>, target: u32) -> bool {
    target != NO_ID
        && host
            .summary(target)
            .is_some_and(|s| s.actor_flags & actor_flags::RESTRICTED != 0)
}

/// The action the round runs: the front of the queue, then the action of
/// the character's script, then another attack on its target.
fn next_action(
    host: &mut Host<'_>,
    cx: &Cx,
    id: u32,
    side: u16,
    me: &SimActorSummary,
    others: &[(u32, u16)],
    st: &mut ActorState,
) -> Option<Slot> {
    if let Some(slot) = st.front() {
        return Some(slot);
    }
    let player = side & combatant_flags::PLAYER_CONTROLLED != 0;
    let party = side & combatant_flags::PARTY != 0;
    if !player && let Some(slot) = ai_bridge::script_action(host, id) {
        st.push(slot);
        return Some(slot);
    }
    // In Solo mode or Stationary AI style (`NPC_AISTYLE_PARTY_STATIONARY = 12`),
    // unmanned companions hold position and do not auto-aggro or chase foes.
    if party && !player {
        let solo = me.actor_flags & actor_flags::SOLO != 0;
        let stationary = me.npc_ai_style == 12;
        if solo || stationary {
            if st.target != NO_ID {
                st.target = NO_ID;
                cmd::set_target(host, id, NO_ID);
            }
            return None;
        }
    }
    let keeps_attacking = st.has(flags::AUTO_ATTACK) && (cx.auto_requeue || !player);
    if !keeps_attacking && player {
        let combat_lapsed = !st.has(flags::AUTO_ATTACK) && me.combat_until_ms <= cx.now;
        if st.target != NO_ID && (!valid_attack_target(host, id, st.target) || combat_lapsed) {
            st.target = NO_ID;
            st.set(flags::TARGET_ALIVE, false);
            cmd::set_target(host, id, NO_ID);
        }
        return None;
    }
    if !valid_attack_target(host, id, st.target) || suited(host, st.target) {
        // When a bashed door or container breaks, stop cleanly rather than
        // auto-acquiring enemies behind it.
        if is_object_target(host, st.target) {
            st.target = NO_ID;
            st.set(
                flags::AUTO_ATTACK
                    | flags::TARGET_ALIVE
                    | flags::FORCE_JUMP_PENDING
                    | flags::FORCE_JUMP_TRIED,
                false,
            );
            if me.target_id != NO_ID {
                cmd::set_target(host, id, NO_ID);
            }
            return None;
        }
        // The Target Defeated pause for the old target came from `step` on
        // the tick it fell. A Force Jump toward it does not carry over to
        // the new target, and a new target gets a fresh Force Jump attempt.
        let reach = host.rules().sighted_cm;
        st.target = ai_bridge::nearest_foe(host, id, side, others, reach)
            .filter(|&foe| !suited(host, foe))
            .unwrap_or(NO_ID);
        st.set(flags::FORCE_JUMP_PENDING | flags::FORCE_JUMP_TRIED, false);
        if st.target == NO_ID {
            st.set(flags::TARGET_ALIVE, false);
            if me.target_id != NO_ID {
                cmd::set_target(host, id, NO_ID);
            }
            return None;
        }
        st.set(flags::AUTO_ATTACK | flags::TARGET_ALIVE, true);
    }
    let slot = Slot {
        flags: slot_flags::AUTO,
        ..Slot::attack(st.target)
    };
    st.push(slot);
    Some(slot)
}

fn start_round(
    host: &mut Host<'_>,
    cx: &Cx,
    id: u32,
    side: u16,
    me: &SimActorSummary,
    others: &[(u32, u16)],
    st: &mut ActorState,
) {
    let Some(slot) = next_action(host, cx, id, side, me, others, st) else {
        return;
    };
    match slot.kind {
        kind::ATTACK | kind::FEAT => attack_round(host, cx, id, side, me, slot, st),
        kind::POWER => {
            // If this power targets another actor (e.g. Force Choke / Push /
            // Lightning on an enemy), verify the target is still alive before
            // casting so queued powers never fire onto dead corpses after combat.
            // Revitalize (TSL rows 173..=175) may target a downed (`life == 2`) ally.
            let target = slot.target;
            let is_revitalize = matches!(slot.row, 173..=175);
            if target != NO_ID && target != id {
                let target_valid = host
                    .summary(target)
                    .is_some_and(|s| s.life == 0 || (is_revitalize && s.life == 2));
                if !target_valid {
                    st.pop();
                    if st.has(flags::NAV) {
                        cmd::stop(host, id);
                        st.set(flags::NAV | flags::MOVED | flags::FORCE_JUMP_PENDING, false);
                    }
                    if slot.flags & slot_flags::SCRIPT != 0 {
                        ai_bridge::failed(host, id, slot.kind, slot.target);
                    }
                    if target == st.target {
                        st.target = NO_ID;
                        cmd::set_target(host, id, NO_ID);
                    }
                    return;
                }
                // Walk into medium Force range (<= 20 m) and clear LOS before
                // casting an offensive power on a living hostile.
                if host.relation(id, target) == relation::HOSTILE {
                    let dist_cm = host.distance_cm(id, target).unwrap_or(i32::MAX);
                    let has_los = host.los(id, target);
                    if dist_cm > 1950 || !has_los {
                        if !st.has(flags::NAV) {
                            cmd::combat_until(host, id, cx.now + host.rules().combat_hold_ms);
                            cmd::chase(host, id, target, 14.0);
                            st.start_nav();
                        }
                        return;
                    }
                    if st.has(flags::NAV) {
                        cmd::stop(host, id);
                        st.set(flags::NAV | flags::MOVED, false);
                    }
                }
            }
            st.pop();
            cmd::cast(host, id, target, slot.point_m(), slot.row);
            // Casting a friendly/self buff out of combat (e.g. Burst of Speed,
            // Heal, Force Aura) must not enter combat or raise DISENGAGE, but
            // still respects a brief 1-round cooldown to prevent tick-spam.
            let enter_combat = cx.in_combat || living_foe(host, id, target);
            if enter_combat {
                begin(host, cx, id, target, kind::POWER, slot, st);
            } else {
                st.next_round_ms = cx.now + host.rules().stagger_ms;
            }
        }
        kind::ITEM if slot.flags & slot_flags::FREE == 0 => {
            let target = if slot.target == NO_ID {
                id
            } else {
                slot.target
            };
            let item_kind = slot.row as u8;
            // Never throw a queued offensive grenade at a dead corpse.
            if target != id && host.summary(target).is_none_or(|s| s.life != 0) {
                st.pop();
                if st.has(flags::NAV) {
                    cmd::stop(host, id);
                    st.set(flags::NAV | flags::MOVED | flags::FORCE_JUMP_PENDING, false);
                }
                if target == st.target {
                    st.target = NO_ID;
                    cmd::set_target(host, id, NO_ID);
                }
                return;
            }
            // Walk into grenade range (28 m, K1 spells.2da range L) and clear
            // line of sight before starting the throw animation.
            if item_kind == consumable_kind::GRENADE && target != id {
                let dist_cm = host.distance_cm(id, target).unwrap_or(i32::MAX);
                let has_los = host.los(id, target);
                let rules = *host.rules();
                if dist_cm > rules.grenade_range_cm || !has_los {
                    if !st.has(flags::NAV) {
                        cmd::combat_until(host, id, cx.now + rules.combat_hold_ms);
                        let chase_m = if has_los {
                            (rules.grenade_range_m * 0.85).fmax(1.0)
                        } else {
                            rules.out_of_sight_chase_m
                        };
                        cmd::chase(host, id, target, chase_m);
                        st.start_nav();
                    }
                    return;
                }
                if st.has(flags::NAV) {
                    cmd::stop(host, id);
                    st.set(flags::NAV | flags::MOVED, false);
                }
            }
            st.pop();
            if let Some(item) = host.find_consumable(id, item_kind, slot.item_id) {
                if item_kind == consumable_kind::MINE {
                    cmd::lay_mine(host, id, item.item_id, me.pos_m);
                } else {
                    trigger_consumable(host, cx.now, id, target, item, st);
                }
                // Using a self-item out of combat (Medpac, Stim, Shield, Mine) must
                // not enter combat or raise DISENGAGE.
                let enter_combat = cx.in_combat || living_foe(host, id, target);
                if enter_combat {
                    begin(host, cx, id, NO_ID, kind::ITEM, slot, st);
                } else {
                    st.next_round_ms = cx.now + host.rules().stagger_ms;
                }
            } else {
                cmd::log_status(
                    host,
                    id,
                    target,
                    cmd::log_key::ITEM_MISSING,
                    [slot.item_id as i32, i32::from(slot.row), 0, 0, 0, 0],
                );
            }
        }
        kind::SWAP => {
            st.pop();
            cmd::swap_weapons(host, id);
            if cx.in_combat || me.combat_until_ms > cx.now {
                st.next_round_ms = cx.now + host.rules().stagger_ms;
            }
        }
        _ => {}
    }
}

/// Starts a round of the action `slot` at the current time.
#[allow(clippy::too_many_arguments)]
fn begin(
    host: &mut Host<'_>,
    cx: &Cx,
    id: u32,
    target: u32,
    round_kind: u8,
    slot: Slot,
    st: &mut ActorState,
) {
    st.set(flags::IN_ROUND, true);
    st.set(flags::FROM_SCRIPT, slot.flags & slot_flags::SCRIPT != 0);
    st.round_conversations = cx.conversations as u16;
    st.round_start_ms = cx.now;
    st.round_target = target;
    st.round_kind = round_kind;
    st.blows_len = 0;
    if matches!(round_kind, kind::POWER | kind::ITEM) {
        st.blows[0].due_ms = slot.row;
    }
    cmd::combat_until(host, id, cx.now + host.rules().combat_hold_ms);
}

/// A round of weapon attacks, with or without an active feat.
#[allow(clippy::too_many_arguments)]
fn attack_round(
    host: &mut Host<'_>,
    cx: &Cx,
    id: u32,
    side: u16,
    me: &SimActorSummary,
    slot: Slot,
    st: &mut ActorState,
) {
    let target = if slot.target == NO_ID {
        st.target
    } else {
        slot.target
    };
    if !valid_attack_target(host, id, target) {
        st.pop();
        if st.has(flags::NAV) {
            cmd::stop(host, id);
            st.set(flags::NAV | flags::MOVED, false);
        }
        if slot.flags & slot_flags::SCRIPT != 0 {
            ai_bridge::failed(host, id, slot.kind, slot.target);
        }
        if target == st.target {
            st.target = NO_ID;
            cmd::set_target(host, id, NO_ID);
        }
        st.set(flags::FORCE_JUMP_PENDING, false);
        return;
    }
    let (Some(foe), Some(my_sheet), Some(foe_sheet)) =
        (host.summary(target), host.sheet(id), host.sheet(target))
    else {
        return;
    };
    let object_target = foe.actor_flags & actor_flags::OBJECT_TARGET != 0;
    let object_melee = object_target && !d20::wields_ranged(&my_sheet);
    // Out of reach or out of sight: Force Jump if eligible (`10..=25 m` LOS,
    // regular ActionAttack, lightsaber, Force Jump feat), otherwise run to
    // the target first.
    let dist_cm = host.distance_cm(id, target).unwrap_or(i32::MAX);
    // Melee attacks on doors and placeables follow KOTOR's `GetUseRange` rule:
    // the attacker's personal space plus the 0.75 m object use range from the
    // nearest action point. A standing attacker may swing up to 0.5 m farther
    // (`MaxAttackRange = DesiredAttackRange + 0.5`).
    let desired_object_m = me.personal_space_m.fmax(0.0) + host.rules().object_use_range_m;
    let reach_cm = if object_melee {
        let limit_m = if st.has(flags::NAV) {
            desired_object_m
        } else {
            desired_object_m + host.rules().object_melee_standing_extra_m
        };
        (limit_m * 100.0) as i32
    } else {
        (me.main_range_m * 100.0) as i32 + 25
    };
    let has_los = host.los(id, target);
    if dist_cm > reach_cm || !has_los {
        if !st.has(flags::NAV) {
            let can_leap = !object_target
                && slot.kind == kind::ATTACK
                && !st.has(flags::FORCE_JUMP_TRIED)
                && has_los
                && (1000..=2500).contains(&dist_cm)
                && d20::wields_lightsaber(&my_sheet)
                && d20::has_force_jump(host, id);
            if can_leap {
                st.set(flags::FORCE_JUMP_TRIED, true);
            }
            if can_leap && cmd::force_leap(host, id, target, 25.0) == 0 {
                st.set(flags::FORCE_JUMP_PENDING, true);
                st.start_nav();
            } else {
                // Draw/ignite weapons while closing distance on a hostile target.
                cmd::combat_until(host, id, cx.now + host.rules().combat_hold_ms);
                // A target out of sight is walked toward until the
                // character sees it, and the round then stops the walk. A
                // chase that ended at the weapon's reach would end at once
                // for a blaster, whose reach is longer than the distance,
                // and the character would stand still forever.
                let range = if has_los {
                    if object_melee {
                        desired_object_m
                    } else {
                        (me.main_range_m * 0.9).fmax(0.5)
                    }
                } else {
                    host.rules().out_of_sight_chase_m
                };
                cmd::chase(host, id, target, range);
                st.start_nav();
            }
        }
        return;
    }
    if st.has(flags::NAV) {
        cmd::stop(host, id);
        st.set(flags::NAV | flags::MOVED, false);
    }
    // The melee stagger: the second fighter of a duel starts 1.5 seconds
    // after the first.
    let melee = !object_target && !d20::wields_ranged(&my_sheet) && !d20::wields_ranged(&foe_sheet);
    if melee && let Some(other) = state::load_actor(host, target) {
        let start = other.round_start_ms + host.rules().stagger_ms;
        let dueling = other.has(flags::IN_ROUND) && other.round_target == id;
        if dueling && other.round_start_ms <= cx.now && cx.now < start {
            st.next_round_ms = start;
            return;
        }
    }
    st.pop();
    let feat = (slot.kind == kind::FEAT)
        .then(|| feats::feat_of(slot.row))
        .flatten()
        .filter(|feat| feat.ranged == d20::wields_ranged(&my_sheet) && host.has_feat(id, slot.row));
    let force_jump_rank = if st.has(flags::FORCE_JUMP_PENDING)
        && slot.kind == kind::ATTACK
        && d20::wields_lightsaber(&my_sheet)
    {
        st.set(flags::FORCE_JUMP_PENDING, false);
        feats::force_jump_rank(host, id)
    } else {
        st.set(flags::FORCE_JUMP_PENDING, false);
        0
    };
    let att = Side {
        id,
        summary: me,
        sheet: &my_sheet,
    };
    let def = Side {
        id: target,
        summary: &foe,
        sheet: &foe_sheet,
    };
    let feat_row = if feat.is_some() {
        slot.row
    } else if force_jump_rank > 0 {
        feats::rows::FORCE_JUMP[usize::from(force_jump_rank.min(3) - 1)]
    } else {
        u16::MAX
    };
    let input = RoundInput {
        game: cx.game,
        feat,
        dist_cm,
        apr_cap: host.rules().apr_cap[usize::from(cx.game.min(1))],
        difficulty: cx.difficulty,
        force_jump_rank,
        first_hit_ms: 0,
    };
    let mut mitigation = Mitigation::of(host, &def, cx.game, damage_pct(cx, &foe));
    let mut round = d20::roll_round(host, &att, &def, &input, &mut mitigation);
    let blows_slice = &round.blows[..round.len];
    let any_deflected = blows_slice.iter().any(|b| b.outcome == outcome::DEFLECTED);
    let any_reflected = blows_slice
        .iter()
        .any(|b| b.outcome == outcome::DEFLECTED && b.flags & blow_bits::REFLECTED != 0);
    let (answer_kind, mut answer_flag) = if any_deflected {
        (0, exchange_flags::ANSWER_GUARD)
    } else {
        match round.blows[0].outcome {
            outcome::HIT | outcome::CRITICAL | outcome::AUTOMATIC => {
                (2, exchange_flags::ANSWER_HURT)
            }
            _ if melee => (0, exchange_flags::ANSWER_GUARD),
            _ => (1, 0),
        }
    };
    if any_reflected {
        answer_flag |= exchange_flags::REFLECTED;
    }
    let anim = host.round_anim(id, target, feat_row, answer_kind, (st.rounds & 0xFF) as u8);
    if let Some(a) = anim {
        round.retime(a.hit_ms, host.rules().swing_ms);
    }

    begin(host, cx, id, target, slot.kind, slot, st);
    st.round_feat = feats::encode_feat(feat);
    st.blows[..round.len].copy_from_slice(&round.blows[..round.len]);
    st.blows_len = round.len.min(MOST_BLOWS) as u8;
    if st.engaged_with != target {
        st.set(flags::INEFFECTIVE_SEEN, false);
    }
    st.engaged_with = target;
    st.target = target;
    st.set(flags::TARGET_ALIVE, !object_target);
    if side & combatant_flags::PARTY != 0 {
        st.set(flags::AUTO_ATTACK, true);
    }
    if me.target_id != target {
        cmd::set_target(host, id, target);
    }
    if !object_target {
        cmd::combat_until(host, target, cx.now + host.rules().combat_hold_ms);
    }
    if round.mods.defense != 0 {
        let def_ms = if feat.is_some_and(|f| f.family == feats::Family::Critical) {
            host.rules().special_attack_defense_ms
        } else {
            host.rules().round_ms
        };
        cmd::defense_penalty(host, id, round.mods.defense as i16, def_ms);
    }
    let first_hit = round.blows[0].due_ms;
    let bolt = if d20::wields_ranged(&my_sheet) {
        exchange_flags::RANGED_BOLT
    } else {
        0
    };
    let (swing, answer) = anim.map_or((u16::MAX, u16::MAX), |a| (a.swing_row, a.answer_row));
    cmd::exchange(
        host,
        id,
        target,
        swing,
        answer,
        first_hit,
        bolt | answer_flag,
    );
}
