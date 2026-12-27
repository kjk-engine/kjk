//! Drives the characters that the game's AI controls (spec section 1.4).
//!
//! In classic combat an enemy, or a companion that no player controls,
//! fights by its NWScript action queue. The game runs the character's
//! `OnCombatRoundEnd` script at the end of each round, and that script
//! queues the next action. At the start of a round this module reads the
//! front action of that queue and turns it into a slot of the character's
//! own queue. A queue that the player filled for a companion always comes
//! first.

use mod_abi::NO_ID;
use mod_abi::sim_v7::{
    SimCmdAdvanceScriptAction, SimCmdFireScriptEvent, advance_status, combatant_flags,
    script_action_kind, script_event_kind, script_queue_flags, sim_cmd,
};
use sim_core::hooks::ValidatedSimCmd;

use crate::host::Host;
use crate::state::{Slot, kind, slot_flags, to_dm};

/// The next action of `entity` from its NWScript queue, if the front action
/// is a combat action.
pub fn script_action(host: &Host<'_>, entity: u32) -> Option<Slot> {
    let head = host.script_head(entity)?;
    if head.queue_len == 0 {
        return None;
    }
    let slot = |kind, row| Slot {
        kind,
        flags: slot_flags::SCRIPT,
        row,
        target: head.target_id,
        point_dm: to_dm(head.target_pos),
        item_id: 0,
    };
    match head.kind {
        // Only an attack on a character is the mod's. A script's attack on a
        // door or placeable (a bash, or `ActionAttack` on an object) has no
        // fighter to read, and the engine strikes the object once a round by
        // itself. TSL's Bao-Dur opens the Telos base's force fields that way.
        script_action_kind::ATTACK
            if head.target_id != NO_ID && host.summary(head.target_id).is_some() =>
        {
            Some(slot(kind::ATTACK, 0))
        }
        script_action_kind::TALENT_FEAT => Some(slot(kind::FEAT, head.spell_or_feat_row)),
        script_action_kind::TALENT_POWER | script_action_kind::CAST => {
            Some(slot(kind::POWER, head.spell_or_feat_row))
        }
        script_action_kind::SWITCH_WEAPONS => Some(slot(kind::SWAP, 0)),
        script_action_kind::MOVE => {
            let range_cm = head.param_a.clamp(0, i32::from(u16::MAX)) as u16;
            let mut slot = slot(kind::MOVE, range_cm);
            if head.flags & script_queue_flags::RUN == 0 {
                slot.flags |= slot_flags::WALK;
            }
            Some(slot)
        }
        _ => None,
    }
}

/// Whether the front action of the NWScript queue of `entity` is an attack,
/// a feat or a Force power: an order to fight.
pub fn script_fights(host: &Host<'_>, entity: u32) -> bool {
    script_action(host, entity)
        .is_some_and(|slot| matches!(slot.kind, kind::ATTACK | kind::FEAT | kind::POWER))
}

/// Ends the front action of the NWScript queue of `entity`.
pub fn advance(host: &mut Host<'_>, entity: u32, status: u8) {
    host.emit(ValidatedSimCmd::AdvanceScriptAction(
        SimCmdAdvanceScriptAction {
            kind: sim_cmd::ADVANCE_SCRIPT_ACTION,
            flags: 0,
            actor: entity,
            status,
            pad: [0; 3],
        },
    ));
}

/// Ends the front action of the NWScript queue of `entity` as done, if it is
/// still the action of kind `kind` on `target` that the module took from it.
pub fn completed(host: &mut Host<'_>, entity: u32, kind: u8, target: u32) {
    if still_front(host, entity, kind, target) {
        advance(host, entity, advance_status::COMPLETED);
    }
}

/// Ends the front action of the NWScript queue of `entity` as failed, if it
/// is still the action of kind `kind` on `target` that the module took from
/// it.
pub fn failed(host: &mut Host<'_>, entity: u32, kind: u8, target: u32) {
    if still_front(host, entity, kind, target) {
        advance(host, entity, advance_status::FAILED);
    }
}

/// Whether the front action of the NWScript queue of `entity` is still the
/// action of kind `kind` on `target`. A front action with no target object
/// (a power cast at a point) matches any target, because a round of an
/// action without a target takes the character's own target. A script can
/// clear the queue and queue another action while a round runs. On the Star
/// Forge, Malak's script clears his attack in the middle of a round and sends
/// him walking to a captive Jedi to drain. The end of the old round must not
/// end that walk, or Malak stops where he stands and never drains the Jedi.
fn still_front(host: &Host<'_>, entity: u32, kind: u8, target: u32) -> bool {
    script_action(host, entity).is_some_and(|front| {
        front.kind == kind && (front.target == NO_ID || front.target == target)
    })
}

/// Runs the `OnCombatRoundEnd` script of `entity`, which picks its next
/// action.
pub fn end_round(host: &mut Host<'_>, entity: u32) {
    host.emit(ValidatedSimCmd::FireScriptEvent(SimCmdFireScriptEvent {
        kind: sim_cmd::FIRE_SCRIPT_EVENT,
        flags: 0,
        actor: entity,
        event_kind: script_event_kind::END_ROUND,
        spell_row: 0,
        user_event_number: 0,
        other: NO_ID,
        perception: 0,
        pad: [0; 3],
    }));
}

/// The foes of a character with the side bits `side`: the hostile
/// characters for a party member, and the party for a hostile one.
pub fn foe_side(side: u16) -> u16 {
    if side & (combatant_flags::PARTY | combatant_flags::ALLY) != 0 {
        combatant_flags::HOSTILE
    } else if side & combatant_flags::HOSTILE != 0 {
        if side & combatant_flags::IGNORE_PARTY != 0 {
            combatant_flags::ALLY
        } else {
            combatant_flags::PARTY | combatant_flags::ALLY
        }
    } else {
        0
    }
}

/// The nearest living foe of `entity` among `others` (id and side bits) that
/// it can see within `reach_cm`. A party member's foes are the characters
/// hostile to the party, and a hostile character's foes are the party. A
/// character on neither side fights whoever is hostile to it, as KOTOR's
/// nearest enemy by reputation.
pub fn nearest_foe(
    host: &Host<'_>,
    entity: u32,
    side: u16,
    others: &[(u32, u16)],
    reach_cm: i32,
) -> Option<u32> {
    let foes = foe_side(side);
    let mut best: Option<(i32, u32)> = None;
    for &(id, other_side) in others {
        let alive =
            other_side & combatant_flags::ALIVE != 0 && other_side & combatant_flags::DOWNED == 0;
        if id == entity || !alive {
            continue;
        }
        let foe = if foes == 0 {
            host.relation(entity, id) == mod_abi::sim_v7::relation::HOSTILE
        } else {
            other_side & foes != 0
        };
        if !foe {
            continue;
        }
        // Undetected stealthed / invisible enemies cannot trigger Enemy Sighted
        // or be auto-targeted.
        if host
            .summary(id)
            .is_some_and(|s| s.actor_flags & mod_abi::sim_v7::actor_flags::STEALTH != 0)
        {
            continue;
        }
        let Some(dist) = host.distance_cm(entity, id) else {
            continue;
        };
        if dist <= reach_cm && best.is_none_or(|(d, _)| dist < d) && host.los(entity, id) {
            best = Some((dist, id));
        }
    }
    best.map(|(_, id)| id)
}
