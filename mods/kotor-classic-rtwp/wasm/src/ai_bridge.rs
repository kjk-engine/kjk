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
    script_action_kind, script_event_kind, sim_cmd,
};

use crate::host;
use crate::state::{Slot, kind, slot_flags, to_dm};

/// The next action of `entity` from its NWScript queue, if the front action
/// is a combat action.
pub fn script_action(entity: u32) -> Option<Slot> {
    let head = host::script_head(entity)?;
    if head.queue_len == 0 {
        return None;
    }
    let slot = |kind, row| Slot {
        kind,
        flags: slot_flags::SCRIPT,
        row,
        target: head.target_id,
        point_dm: to_dm(head.target_pos),
    };
    match head.kind {
        script_action_kind::ATTACK if head.target_id != NO_ID => Some(slot(kind::ATTACK, 0)),
        script_action_kind::TALENT_FEAT => Some(slot(kind::FEAT, head.spell_or_feat_row)),
        script_action_kind::TALENT_POWER | script_action_kind::CAST => {
            Some(slot(kind::POWER, head.spell_or_feat_row))
        }
        script_action_kind::SWITCH_WEAPONS => Some(slot(kind::SWAP, 0)),
        script_action_kind::MOVE => Some(slot(kind::MOVE, 0)),
        _ => None,
    }
}

/// Ends the front action of the NWScript queue of `entity`.
pub fn advance(entity: u32, status: u8) {
    host::emit(&SimCmdAdvanceScriptAction {
        kind: sim_cmd::ADVANCE_SCRIPT_ACTION,
        flags: 0,
        actor: entity,
        status,
        pad: [0; 3],
    });
}

pub fn completed(entity: u32) {
    advance(entity, advance_status::COMPLETED);
}

pub fn failed(entity: u32) {
    advance(entity, advance_status::FAILED);
}

/// Runs the `OnCombatRoundEnd` script of `entity`, which picks its next
/// action.
pub fn end_round(entity: u32) {
    host::emit(&SimCmdFireScriptEvent {
        kind: sim_cmd::FIRE_SCRIPT_EVENT,
        flags: 0,
        actor: entity,
        event_kind: script_event_kind::END_ROUND,
        spell_row: 0,
        user_event_number: 0,
        other: NO_ID,
        perception: 0,
        pad: [0; 3],
    });
}

/// The foes of a character with the side bits `side`: the hostile
/// characters for a party member, and the party for a hostile one.
pub fn foe_side(side: u16) -> u16 {
    if side & combatant_flags::PARTY != 0 {
        combatant_flags::HOSTILE
    } else if side & combatant_flags::HOSTILE != 0 {
        combatant_flags::PARTY
    } else {
        0
    }
}

/// The nearest living foe of `entity` among `others` (id and side bits) that
/// it can see within `reach_cm`.
pub fn nearest_foe(entity: u32, side: u16, others: &[(u32, u16)], reach_cm: i32) -> Option<u32> {
    let foes = foe_side(side);
    let mut best: Option<(i32, u32)> = None;
    for &(id, other_side) in others {
        let alive =
            other_side & combatant_flags::ALIVE != 0 && other_side & combatant_flags::DOWNED == 0;
        if id == entity || !alive || other_side & foes == 0 {
            continue;
        }
        let Some(dist) = host::distance_cm(entity, id) else {
            continue;
        };
        if dist <= reach_cm && best.is_none_or(|(d, _)| dist < d) && host::los(entity, id) {
            best = Some((dist, id));
        }
    }
    best.map(|(_, id)| id)
}
