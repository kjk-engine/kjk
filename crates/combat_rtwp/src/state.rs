//! Host helpers for reading and writing the three Classic combat rows
//! defined in `combat_rtwp_types`.

pub use combat_rtwp_types::rows::*;

use mod_abi::NO_ID;

use crate::Rules;
use crate::host::Host;

/// The party members among `others` (entity ID and side bits).
fn party(others: &[(u32, u16)]) -> impl Iterator<Item = &(u32, u16)> {
    others
        .iter()
        .filter(|(_, side)| side & mod_abi::sim_v7::combatant_flags::PARTY != 0)
}

/// Returns the newest copy of [`PartyMemory`] among the party members of `others`,
/// or an empty memory when none is stored.
pub fn read_party(host: &Host<'_>, others: &[(u32, u16)]) -> PartyMemory {
    let mut newest: Option<PartyMemory> = None;
    for &(id, _) in party(others) {
        if let Some(memory) = host.read_row::<PartyMemory>(id)
            && newest.is_none_or(|old| memory.written_ms >= old.written_ms)
        {
            newest = Some(memory);
        }
    }
    newest.unwrap_or(PartyMemory::default())
}

/// Writes `memory` stamped with `now` onto every party member of `others` when
/// it differs from `before`.
pub fn write_party(
    host: &mut Host<'_>,
    mut memory: PartyMemory,
    before: &PartyMemory,
    others: &[(u32, u16)],
    now: u64,
) {
    if memory == *before {
        return;
    }
    memory.written_ms = now;
    for &(id, _) in party(others) {
        host.write_row(id, &memory);
    }
}

/// Reads `entity`'s [`ActorState`] row, or returns `None` while Classic combat
/// is off for it.
pub fn load_actor(host: &Host<'_>, entity: u32) -> Option<ActorState> {
    host.read_row(entity)
}

/// Writes `st` and its derived [`HudSync`] row onto `entity` when changed.
pub fn store_actor(host: &mut Host<'_>, entity: u32, st: &ActorState, before: Option<&ActorState>) {
    if before == Some(st) {
        return;
    }
    host.write_row(entity, st);
    let hud = actor_hud_sync(st, host.rules());
    if host.read_row::<HudSync>(entity).as_ref() != Some(&hud) {
        host.write_row(entity, &hud);
    }
}

/// Removes `entity`'s `rtwp_actor`, `rtwp_hud_sync`, and `rtwp_party` rows.
pub fn remove_actor(host: &mut Host<'_>, entity: u32) {
    host.remove_row::<ActorState>(entity);
    host.remove_row::<HudSync>(entity);
    host.remove_row::<PartyMemory>(entity);
}

/// Builds the replicated [`HudSync`] row derived from `st`.
pub fn actor_hud_sync(st: &ActorState, rules: &Rules) -> HudSync {
    let in_round = st.has(flags::IN_ROUND);
    // Match KOTOR's `CSWGuiMainInterface::UpdateQueue`: while a round is
    // actively executing (`in_round`), slot 0 (`LBL_QUEUE0`, the large
    // active icon) shows the executing round's action, and slots 1..4 show
    // the pending queued actions behind it.
    let active_slot = (in_round && st.round_kind != kind::NONE).then(|| {
        let row = match st.round_kind {
            kind::FEAT => crate::feats::feat_row(st.round_feat),
            kind::POWER | kind::ITEM if st.blows_len == 0 => st.blows[0].due_ms,
            _ => 0,
        };
        Slot {
            kind: st.round_kind,
            row,
            target: st.round_target,
            ..Slot::default()
        }
    });
    let total = (usize::from(active_slot.is_some()) + usize::from(st.queue_len)).min(QUEUE_SLOTS);
    let mut slot_kinds = [0u8; QUEUE_SLOTS];
    let mut slot_rows = [0u16; QUEUE_SLOTS];
    let mut out = 0usize;
    if let Some(slot) = active_slot {
        slot_kinds[0] = slot.kind;
        slot_rows[0] = slot.row;
        out = 1;
    }
    for i in 0..usize::from(st.queue_len) {
        if out >= QUEUE_SLOTS {
            break;
        }
        let slot = st.queue[i];
        slot_kinds[out] = slot.kind;
        slot_rows[out] = slot.row;
        out += 1;
    }
    HudSync {
        in_round,
        auto_attack: st.has(flags::AUTO_ATTACK),
        tsl: st.game == 1,
        closing: st.has(flags::NAV) && st.has(flags::AUTO_ATTACK),
        move_cancelled: st.has(flags::MOVE_CANCELLED),
        queue_len: total as u8,
        blows_len: st.blows_len,
        slot_kinds,
        slot_rows,
        target: st.target,
        round_start_ms: st.round_start_ms as u32,
        round_ms: rules.round_ms as u16,
        rounds: st.rounds,
        front_target: st.front().map_or(NO_ID, |slot| slot.target),
    }
}
