//! The Enemy Sighted pause, and the delay that a door action puts on it and
//! on the Mine Sighted pause.
//!
//! K1 checks for a sighted enemy once a frame, from the character the player
//! controls. An enemy is sighted when it is a living, hostile character that
//! is not in stealth, less than 30 metres from that character, and in its
//! line of sight. The game pauses when an enemy is sighted, the character
//! who sees it is not in combat, and the party has not seen an enemy
//! recently.
//!
//! The party remembers that it saw an enemy for 10 seconds after the last
//! one went out of view. When any party member leaves combat, the memory
//! ends as soon as no enemy is in view. When a conversation starts, the
//! memory is cleared, so an enemy still in view when the conversation ends
//! pauses the game once.
//!
//! In co-op, every character that a player controls looks for enemies, and
//! the party shares one memory. The game pauses when one of the characters
//! who see an enemy is out of combat. K1 is single-player, so this part is
//! kjk's own rule.
//!
//! When the player opens, unlocks or bashes a door, K1 holds back the next
//! Enemy Sighted or Mine Sighted pause that comes within 5 seconds. The
//! held pause fires 1 second later, if no character that a player controls
//! is in combat by then. K1 keeps such a pause stored when that character
//! is in combat, and then never pauses for an enemy or a mine again until
//! the player leaves the area. kjk drops the held pause instead
//! (`QUIRKS.md`).

use mod_abi::sim_v7::{CombatStepCtx, actor_flags, combat_ctx_flags, combatant_flags};

use crate::ai_bridge;
use crate::autopause::{self, Pending, Triggers};
use crate::host::Host;
use crate::rounds::Cx;
use crate::state::{ActorState, PartyMemory, flags};

/// The characters that players control among `others` (id and side bits)
/// that stand: living and not knocked out.
fn players(others: &[(u32, u16)]) -> impl Iterator<Item = &(u32, u16)> {
    others.iter().filter(|(_, side)| {
        let wanted = combatant_flags::PARTY | combatant_flags::PLAYER_CONTROLLED;
        side & wanted == wanted
            && side & combatant_flags::ALIVE != 0
            && side & combatant_flags::DOWNED == 0
    })
}

/// What the characters that players control see.
#[derive(Clone, Copy, Default)]
struct Sight {
    /// One of them sees an enemy.
    enemy: bool,
    /// One of them who sees an enemy is out of combat.
    calm_seer: bool,
}

/// Whether `id` takes part in a conversation right now.
fn is_talking(host: &Host<'_>, id: u32) -> bool {
    host.summary(id)
        .is_some_and(|s| s.actor_flags & actor_flags::IN_CONVERSATION != 0)
}

/// The characters that players control who are not taking part in a
/// conversation.
fn free_players<'a>(
    host: &'a Host<'_>,
    others: &'a [(u32, u16)],
) -> impl Iterator<Item = &'a (u32, u16)> {
    players(others).filter(|&&(id, _)| !is_talking(host, id))
}

fn sight(host: &Host<'_>, others: &[(u32, u16)]) -> Sight {
    // K1's test is strictly less than the distance.
    let reach = host.rules().pause_sight_cm - 1;
    let mut sight = Sight::default();
    for &(id, side) in free_players(host, others) {
        if ai_bridge::nearest_foe(host, id, side, others, reach).is_some() {
            sight.enemy = true;
            sight.calm_seer |= side & combatant_flags::IN_COMBAT == 0;
        }
    }
    sight
}

/// Whether every character that a player controls is in a conversation.
fn all_talking(host: &Host<'_>, others: &[(u32, u16)]) -> bool {
    players(others).next().is_some() && free_players(host, others).next().is_none()
}

/// Whether a character that a player controls (and is not in a conversation)
/// is in combat.
fn player_in_combat(host: &Host<'_>, others: &[(u32, u16)]) -> bool {
    free_players(host, others).any(|(_, side)| side & combatant_flags::IN_COMBAT != 0)
}

/// Notes each party member's combat bit, and says whether any of them left
/// combat since the last step.
fn left_combat(host: &mut Host<'_>, others: &[(u32, u16)]) -> bool {
    let mut left = false;
    for &(id, side) in others {
        if side & combatant_flags::PARTY == 0 {
            continue;
        }
        let Some(before) = ActorState::load(host, id) else {
            continue;
        };
        let fighting = side & combatant_flags::IN_COMBAT != 0;
        if before.has(flags::IN_COMBAT_SEEN) == fighting {
            continue;
        }
        left |= !fighting;
        let mut st = before;
        st.set(flags::IN_COMBAT_SEEN, fighting);
        st.store(host, id, Some(&before));
    }
    left
}

/// Asks for the pause `reason` now, or holds it back when a door action's
/// delay is running. A held pause ends the delay.
fn raise_or_hold(
    host: &Host<'_>,
    memory: &mut PartyMemory,
    now: u64,
    reason: u16,
    pause: &mut Pending,
) {
    if now < memory.door_until_ms {
        memory.held_reason = reason;
        memory.held_at_ms = now + host.rules().door_recheck_ms;
        memory.door_until_ms = 0;
    } else {
        pause.raise(reason);
    }
}

/// The party's check for a sighted enemy, once a step, after every
/// character's own step. `paused` is set on a step that runs while the game
/// is paused.
pub fn tick(
    host: &mut Host<'_>,
    cx: &Cx,
    others: &[(u32, u16)],
    pause: &mut Pending,
    ctx: &CombatStepCtx,
    paused: bool,
) {
    let before = PartyMemory::read(host, others);
    let mut memory = before;
    let now = cx.now;
    let rules = *host.rules();
    // A player opened, unlocked or bashed a door on this step.
    if ctx.flags & combat_ctx_flags::DOOR_USED != 0 {
        memory.door_until_ms = now + rules.door_delay_ms;
    }
    if left_combat(host, others) {
        memory.seen_until_ms = now;
    }
    // A world-stopping conversation clears the memory but leaves its time as
    // it was. The host does not run this step while a conversation holds the
    // world, and only counts world-stopping conversations in `conversations`.
    // A guest's private conversation leaves the party's memory intact and only
    // leaves the talking characters out of `sight`.
    let new_conversation = memory
        .conversations
        .is_some_and(|seen| seen != ctx.conversations);
    memory.conversations = Some(ctx.conversations);
    let talking = all_talking(host, others);
    if talking || new_conversation {
        memory.enemy_seen = false;
    }
    if !talking && !paused {
        // A pause that the door delay held back fires once its second has
        // passed, unless a character that a player controls is in combat.
        if memory.held_reason != 0 && now >= memory.held_at_ms {
            if !player_in_combat(host, others) {
                pause.raise(memory.held_reason);
            }
            memory.held_reason = 0;
        }
        let seen = sight(host, others);
        if seen.calm_seer
            && !memory.enemy_seen
            && memory.held_reason == 0
            && cx.triggers.enemy_sighted
        {
            raise_or_hold(host, &mut memory, now, autopause::ENEMY_SIGHTED, pause);
        }
        if seen.enemy {
            memory.enemy_seen = true;
            memory.seen_until_ms = now + rules.enemy_seen_ms;
        } else if now >= memory.seen_until_ms {
            memory.enemy_seen = false;
        }
    }
    memory.write(host, &before, others, now);
}

/// Turning classic combat on in the middle of a fight does not pause the
/// game: an enemy already in view counts as seen.
pub fn switch_on(host: &mut Host<'_>, now: u64, others: &[(u32, u16)]) {
    let before = PartyMemory::read(host, others);
    let mut memory = before;
    if sight(host, others).enemy {
        memory.enemy_seen = true;
        memory.seen_until_ms = now + host.rules().enemy_seen_ms;
    }
    memory.write(host, &before, others, now);
}

/// How far away a detected mine triggers Mine Sighted in KOTOR 2, in
/// centimetres (matches `targeting.classic.keep_other_m_tsl`, because a mine
/// is never marked as a hostile creature or hostile placeable).
const TSL_MINE_SIGHT_CM: i32 = 1000;

/// Maximum distance in centimetres at which a detected mine triggers Mine
/// Sighted (strict `<`). KOTOR 1 uses `pause_sight_cm`; KOTOR 2 uses
/// `TSL_MINE_SIGHT_CM`.
fn mine_sight_range_cm(host: &Host<'_>, tsl: bool) -> i32 {
    if tsl {
        TSL_MINE_SIGHT_CM
    } else {
        host.rules().pause_sight_cm
    }
}

/// The view saw a hostile mine (`MINE_SIGHTED`). The game pauses now, or
/// once the door delay's second has passed. While a held pause waits, no
/// mine pauses the game. A mine outside the game's Mine Sighted range is
/// ignored.
pub fn mine_sighted(
    host: &mut Host<'_>,
    ctx: &mod_abi::ActionCtx,
    payload: &[u8],
    others: &[(u32, u16)],
) {
    if !Triggers::read(host).mine_sighted {
        return;
    }
    let mine_id = payload
        .first_chunk::<4>()
        .map(|b| u32::from_le_bytes(*b))
        .unwrap_or(ctx.target);
    let tsl = ActorState::load(host, ctx.actor)
        .or_else(|| {
            crate::mode_active_actor(host, ctx.actor).and_then(|id| ActorState::load(host, id))
        })
        .is_some_and(|st| st.game != 0);
    if mine_id != mod_abi::NO_ID
        && let Some(dist_cm) = host.distance_cm(ctx.actor, mine_id)
        && dist_cm >= mine_sight_range_cm(host, tsl)
    {
        return;
    }
    if PartyMemory::read(host, others).held_reason != 0 {
        return;
    }
    input_pause(host, ctx.now_ms, others, autopause::MINE_SIGHTED);
}

/// Asks for the pause `reason`, which an input started, now or once the door
/// delay's second has passed. In K1 every automatic pause goes through the
/// same door delay.
pub fn input_pause(host: &mut Host<'_>, now: u64, others: &[(u32, u16)], reason: u16) {
    let before = PartyMemory::read(host, others);
    let mut memory = before;
    let mut pause = Pending::default();
    raise_or_hold(host, &mut memory, now, reason, &mut pause);
    memory.write(host, &before, others, now);
    pause.emit(host);
}
