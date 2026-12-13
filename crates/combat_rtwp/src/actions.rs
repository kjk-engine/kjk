//! The commands the player gives through the mod's inputs (spec section
//! 1.2).
//!
//! Most commands only change the character's queue or target. They take no
//! game time, so they work the same while the game is paused. The round
//! clock runs the queued actions once the game goes on.

use mod_abi::kotor_hud::{self, tag, use_consumable_flags};
use mod_abi::sim_v7::actor_flags;
use mod_abi::{ActionCtx, NO_ID};

use crate::cmd;
use crate::host::Host;
use crate::state::{ActorState, Slot, flags, kind, slot_flags, to_dm};

/// One command, read from an input's payload.
enum Command {
    Push(Slot),
    Cancel(usize),
    Clear,
    Move([i16; 3]),
    Target(u32),
    Item {
        kind: u8,
        free: bool,
        target: u32,
        item_id: u32,
    },
}

/// Runs the input `ctx.tag` with its payload.
pub fn run(host: &mut Host<'_>, ctx: &ActionCtx, payload: &[u8]) {
    if ctx.tag == tag::MINE_SIGHTED {
        if crate::mode_active_actor(host, ctx.actor).is_some() {
            let others = host.combatants();
            crate::sighted::mine_sighted(host, ctx, payload, &others);
        }
        return;
    }
    let Some((command, actor_override)) = read(ctx, payload) else {
        return;
    };
    let actor = if actor_override == NO_ID {
        ctx.actor
    } else {
        actor_override
    };
    if !host.may_command(actor) {
        return;
    }
    // Without a row, classic combat is off and the input does nothing.
    let Some(before) = ActorState::load(host, actor) else {
        return;
    };
    if refused_in_suit(host, actor, &command) {
        return;
    }
    let mut st = before;
    apply(host, actor, command, &mut st);
    st.store(host, actor, Some(&before));
}

/// Reads the shared payload of `ctx.tag` via `mod_abi::kotor_hud` and returns
/// `(command, actor_override)` where `NO_ID` means `ctx.actor`.
fn read(ctx: &ActionCtx, payload: &[u8]) -> Option<(Command, u32)> {
    let trailing_actor = |bytes: &[u8]| {
        if bytes.len() >= 4 {
            u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
        } else {
            NO_ID
        }
    };
    match ctx.tag {
        tag::QUEUE_PUSH if payload.is_empty() => {
            Some((Command::Push(Slot::attack(ctx.target)), NO_ID))
        }
        tag::QUEUE_PUSH => {
            let q = kotor_hud::decode_queue_push(payload)?;
            Some((
                Command::Push(Slot {
                    kind: q.kind,
                    flags: q.flags & slot_flags::FREE,
                    row: q.row,
                    target: q.target,
                    point_dm: to_dm(q.point),
                    item_id: 0,
                }),
                q.actor,
            ))
        }
        tag::QUEUE_CANCEL => {
            let (slot, actor) = kotor_hud::decode_queue_cancel(payload);
            Some((Command::Cancel(usize::from(slot)), actor))
        }
        tag::QUEUE_CLEAR => Some((Command::Clear, trailing_actor(payload))),
        tag::CLICK_MOVE => {
            let (point, actor) = kotor_hud::decode_click_move(payload)?;
            Some((Command::Move(to_dm(point)), actor))
        }
        tag::SET_TARGET => {
            let (target, actor) = kotor_hud::decode_set_target(payload)?;
            Some((Command::Target(target), actor))
        }
        tag::SWAP_WEAPONS => Some((
            Command::Push(Slot {
                kind: kind::SWAP,
                ..Slot::default()
            }),
            trailing_actor(payload),
        )),
        tag::USE_CONSUMABLE => {
            let u = kotor_hud::decode_use_consumable(payload)?;
            Some((
                Command::Item {
                    kind: u.kind,
                    free: u.flags & use_consumable_flags::FREE != 0,
                    target: u.target,
                    item_id: u.item_id,
                },
                u.actor,
            ))
        }
        tag::USE_CONSUMABLE_LEGACY => {
            let u = kotor_hud::decode_use_consumable_legacy(payload)?;
            Some((
                Command::Item {
                    kind: u.kind,
                    free: u.flags & use_consumable_flags::FREE != 0,
                    target: u.target,
                    item_id: u.item_id,
                },
                u.actor,
            ))
        }
        tag::USE_POWER => {
            let p = kotor_hud::decode_use_power(payload)?;
            Some((
                Command::Push(Slot {
                    kind: kind::POWER,
                    row: p.row,
                    target: p.target,
                    point_dm: to_dm(p.point),
                    ..Slot::default()
                }),
                p.actor,
            ))
        }
        tag::USE_FEAT => {
            let f = kotor_hud::decode_use_feat(payload)?;
            Some((
                Command::Push(Slot {
                    kind: kind::FEAT,
                    row: f.row,
                    target: f.target,
                    ..Slot::default()
                }),
                f.actor,
            ))
        }
        _ => None,
    }
}

/// Whether the player restrict mode (the envirosuit, the space suit) refuses
/// `command` for `actor`. Both games then give the party no attack, no Force
/// power, no feat, no weapon swap and no item. A move, a target and the
/// queue's own buttons still work.
fn refused_in_suit(host: &Host<'_>, actor: u32, command: &Command) -> bool {
    let acts = match command {
        Command::Push(slot) => slot.kind != kind::MOVE,
        Command::Item { .. } => true,
        _ => false,
    };
    acts && host
        .summary(actor)
        .is_some_and(|me| me.actor_flags & actor_flags::RESTRICTED != 0)
}

fn apply(host: &mut Host<'_>, actor: u32, command: Command, st: &mut ActorState) {
    st.set(flags::MOVE_CANCELLED, false);
    match command {
        Command::Push(mut slot) => {
            let had_nav = st.has(flags::NAV);
            if st.drop_auto() && had_nav {
                cmd::stop(host, actor);
            }
            if matches!(slot.kind, kind::ATTACK | kind::FEAT) {
                if slot.target == NO_ID {
                    slot.target = st.target;
                }
                if slot.target == NO_ID || slot.target == actor {
                    return;
                }
                choose_target(host, actor, slot.target, st);
            } else if !st.has(flags::IN_ROUND)
                && st.target == NO_ID
                && matches!(slot.kind, kind::POWER | kind::ITEM)
                && (slot.target == NO_ID || slot.target == actor)
            {
                // Authentic KOTOR (`DoPersonalAction`): out-of-combat personal
                // actions replace any earlier pending OOC actions rather than
                // piling up behind them.
                st.queue_len = 0;
            }
            st.push(slot);
        }
        Command::Cancel(index) => {
            // While a round is executing:
            // - `BTN_CLEARONE` / `BTN_CLEARONE2` send 0: authentic KOTOR pops
            //   the newest pending action, or cancels the running round when no
            //   pending actions remain.
            // - `LBL_QUEUE1..3` send 1..3: map directly to pending slot `index - 1`.
            if st.has(flags::IN_ROUND) {
                if index == 0 {
                    if st.queue_len > 0 {
                        let last = usize::from(st.queue_len - 1);
                        st.cancel(last);
                    } else {
                        st.set(flags::IN_ROUND | flags::AUTO_ATTACK, false);
                        st.blows_len = 0;
                    }
                } else {
                    st.cancel(index - 1);
                }
            } else {
                st.cancel(index);
            }
        }
        Command::Clear => {
            st.clear_all();
            st.set(
                flags::FORCE_JUMP_PENDING | flags::FORCE_JUMP_TRIED | flags::TARGET_ALIVE,
                false,
            );
            cmd::set_target(host, actor, NO_ID);
        }
        Command::Move(point_dm) => {
            st.set(flags::FORCE_JUMP_PENDING, false);
            st.move_to(point_dm);
        }
        Command::Target(target) => choose_target(host, actor, target, st),
        Command::Item {
            kind,
            free,
            target,
            item_id,
        } => use_item(host, actor, kind, free, target, item_id, st),
    }
}

/// Makes `target` the character's target. The character keeps attacking
/// it when its queue runs empty.
fn choose_target(host: &mut Host<'_>, actor: u32, target: u32, st: &mut ActorState) {
    if st.target != target {
        st.set(flags::FORCE_JUMP_TRIED, false);
    }
    st.target = target;
    st.set(flags::AUTO_ATTACK, target != NO_ID);
    cmd::set_target(host, actor, target);
}

/// An item from the inventory screen takes no round, once per round. While
/// the game is paused, the item waits in the queue and is used as soon as
/// the game goes on. A second item in the same round, or an item used from
/// the action bar, waits for the character's next round.
fn use_item(
    host: &mut Host<'_>,
    actor: u32,
    item_kind: u8,
    free: bool,
    target: u32,
    item_id: u32,
    st: &mut ActorState,
) {
    let target = if target == NO_ID { actor } else { target };
    let free = free
        && item_kind != mod_abi::sim_v7::consumable_kind::MINE
        && host.setting_bool("free_item_per_round", true);
    let slot = Slot {
        kind: kind::ITEM,
        flags: if free { slot_flags::FREE } else { 0 },
        row: u16::from(item_kind),
        target,
        item_id,
        ..Slot::default()
    };
    if free
        && !st.has(flags::FREE_ITEM_USED)
        && let Some(item) = host.find_consumable(actor, item_kind, item_id)
        && cmd::use_item(host, actor, target, item.item_id, item.spell_row) == 0
    {
        st.set(flags::FREE_ITEM_USED, true);
        return;
    }
    st.push(slot);
}
