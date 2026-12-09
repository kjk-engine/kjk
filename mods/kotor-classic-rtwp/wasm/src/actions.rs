//! The commands the player gives through the mod's inputs (spec section
//! 1.2).
//!
//! Most commands only change the character's queue or target. They take no
//! game time, so they work the same while the game is paused. The round
//! clock runs the queued actions once the game goes on.

use mod_abi::sim_v7::relation;
use mod_abi::{ActionCtx, NO_ID};

use crate::autopause;
use crate::cmd;
use crate::host;
use crate::state::{ActorState, Slot, flags, kind, slot_flags, to_dm};

/// The `tag` of each input in `mod.toml`.
pub mod tag {
    pub const QUEUE_PUSH: u16 = 1;
    pub const QUEUE_CANCEL: u16 = 2;
    pub const QUEUE_CLEAR: u16 = 3;
    pub const CLICK_MOVE: u16 = 4;
    pub const SET_TARGET: u16 = 5;
    pub const TOGGLE_PAUSE: u16 = 6;
    pub const SWAP_WEAPONS: u16 = 7;
    pub const USE_CONSUMABLE: u16 = 8;
    pub const USE_POWER: u16 = 9;
    pub const USE_FEAT: u16 = 10;
    pub const MINE_SIGHTED: u16 = 11;
}

/// One command, read from an input's payload.
enum Command {
    Push(Slot),
    Cancel(usize),
    Clear,
    Move([i16; 3]),
    Target(u32),
    Item { kind: u8, free: bool, target: u32 },
}

/// Reads the little-endian fields of a payload one after the other.
struct Fields<'a>(&'a [u8]);

impl Fields<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (head, rest) = self.0.split_first_chunk::<N>()?;
        self.0 = rest;
        Some(*head)
    }

    fn u8(&mut self) -> Option<u8> {
        self.take::<1>().map(|[b]| b)
    }

    fn u16(&mut self) -> Option<u16> {
        self.take().map(u16::from_le_bytes)
    }

    fn u32(&mut self) -> Option<u32> {
        self.take().map(u32::from_le_bytes)
    }

    /// A point in metres, kept in whole decimetres.
    fn point(&mut self) -> Option<[i16; 3]> {
        let mut point = [0.0f32; 3];
        for axis in &mut point {
            *axis = f32::from_le_bytes(self.take()?);
        }
        Some(to_dm(point))
    }
}

/// Runs the input `ctx.tag` with its payload.
pub fn run(ctx: &ActionCtx, payload: &[u8]) {
    if ctx.tag == tag::TOGGLE_PAUSE {
        // Space is also bound to Jump in stock Jedi Academy mode; while
        // classic combat is off, ignore the input completely.
        if let Some(state_actor) = crate::mode_active_actor(ctx.actor) {
            toggle_pause(ctx.actor, state_actor, payload);
        }
        return;
    }
    if ctx.tag == tag::MINE_SIGHTED {
        if crate::mode_active_actor(ctx.actor).is_some() && autopause::Triggers::read().mine_sighted
        {
            autopause::request(autopause::MINE_SIGHTED, 0);
        }
        return;
    }
    let mut fields = Fields(payload);
    let Some(command) = read(ctx, &mut fields) else {
        return;
    };
    // A payload may name the party member the command is for after its
    // own fields. Without one, the command is for the acting character.
    let actor = match fields.u32() {
        Some(other)
            if matches!(
                host::relation(ctx.actor, other),
                relation::ITSELF | relation::PARTY
            ) =>
        {
            other
        }
        _ => ctx.actor,
    };
    // Without a row, classic combat is off and the input does nothing.
    let Some(before) = ActorState::load(actor) else {
        return;
    };
    let mut st = before;
    apply(actor, command, &mut st);
    st.store(actor, Some(&before));
}

/// The payload of each input:
///
/// | Input | Payload |
/// | --- | --- |
/// | queue_push | nothing (attack the current target), or kind u8, flags u8, row u16, target u32, point 3 × f32 |
/// | queue_cancel | nothing (slot 0), or slot u8 |
/// | queue_clear | nothing |
/// | click_move | point 3 × f32 |
/// | set_target | target u32 |
/// | swap_weapons | nothing |
/// | use_consumable | kind u8, flags u8 (1 for a free use), then an optional target u32 |
/// | use_power | row u16, target u32, point 3 × f32 |
/// | use_feat | row u16, target u32 |
///
/// Every payload may end with the party member the command is for.
fn read(ctx: &ActionCtx, f: &mut Fields) -> Option<Command> {
    let command = match ctx.tag {
        tag::QUEUE_PUSH if f.0.is_empty() => Command::Push(Slot::attack(ctx.target)),
        tag::QUEUE_PUSH => Command::Push(Slot {
            kind: f.u8()?,
            flags: f.u8()? & slot_flags::FREE,
            row: f.u16()?,
            target: f.u32()?,
            point_dm: f.point()?,
        }),
        tag::QUEUE_CANCEL => Command::Cancel(usize::from(f.u8().unwrap_or(0))),
        tag::QUEUE_CLEAR => Command::Clear,
        tag::CLICK_MOVE => Command::Move(f.point()?),
        tag::SET_TARGET => Command::Target(f.u32()?),
        tag::SWAP_WEAPONS => Command::Push(Slot {
            kind: kind::SWAP,
            ..Slot::default()
        }),
        tag::USE_CONSUMABLE => Command::Item {
            kind: f.u8()?,
            free: f.u8()? & 1 != 0,
            target: f.u32().unwrap_or(NO_ID),
        },
        tag::USE_POWER => Command::Push(Slot {
            kind: kind::POWER,
            row: f.u16()?,
            target: f.u32()?,
            point_dm: f.point()?,
            ..Slot::default()
        }),
        tag::USE_FEAT => Command::Push(Slot {
            kind: kind::FEAT,
            row: f.u16()?,
            target: f.u32()?,
            ..Slot::default()
        }),
        _ => return None,
    };
    Some(command)
}

fn apply(actor: u32, command: Command, st: &mut ActorState) {
    match command {
        Command::Push(mut slot) => {
            let had_nav = st.has(flags::NAV);
            if st.drop_auto() && had_nav {
                cmd::stop(actor);
            }
            if matches!(slot.kind, kind::ATTACK | kind::FEAT) {
                if slot.target == NO_ID {
                    slot.target = st.target;
                }
                if slot.target == NO_ID || slot.target == actor {
                    return;
                }
                choose_target(actor, slot.target, st);
            }
            st.push(slot);
        }
        Command::Cancel(index) => {
            st.cancel(index);
        }
        Command::Clear => {
            st.clear_all();
            st.set(flags::FORCE_JUMP_PENDING | flags::TARGET_ALIVE, false);
            cmd::set_target(actor, NO_ID);
        }
        Command::Move(point_dm) => {
            st.set(flags::FORCE_JUMP_PENDING, false);
            st.move_to(point_dm);
        }
        Command::Target(target) => choose_target(actor, target, st),
        Command::Item { kind, free, target } => use_item(actor, kind, free, target, st),
    }
}

/// Makes `target` the character's target. The character keeps attacking
/// it when its queue runs empty.
fn choose_target(actor: u32, target: u32, st: &mut ActorState) {
    st.target = target;
    st.set(flags::AUTO_ATTACK, target != NO_ID);
    cmd::set_target(actor, target);
}

/// An item from the inventory screen takes no round, once per round. While
/// the game is paused, the item waits in the queue and is used as soon as
/// the game goes on. A second item in the same round, or an item used from
/// the action bar, waits for the character's next round.
fn use_item(actor: u32, item_kind: u8, free: bool, target: u32, st: &mut ActorState) {
    let target = if target == NO_ID { actor } else { target };
    let free = free && host::setting_bool("free_item_per_round", true);
    let slot = Slot {
        kind: kind::ITEM,
        flags: if free { slot_flags::FREE } else { 0 },
        row: u16::from(item_kind),
        target,
        ..Slot::default()
    };
    if free
        && !st.has(flags::FREE_ITEM_USED)
        && let Some(item) = host::first_consumable(actor, item_kind)
        && cmd::use_item(actor, target, item.item_id, item.spell_row) == 0
    {
        st.set(flags::FREE_ITEM_USED, true);
        return;
    }
    st.push(slot);
}

/// Pauses or resumes the game according to the optional first payload byte:
/// `0` (or empty, as sent by the `Space` keyboard binding) toggles, `1`
/// requests a manual pause, and `2` resumes.
///
/// `ActionCtx` carries no paused bit, so for a toggle the module tells a
/// paused game apart by issuing a no-op non-pause-safe command
/// (`SetCombatUntil` with the actor's own current value): the host rejects
/// it with `SIM_ERR_PAUSED_FORBIDDEN` (`-7`) only while paused. When a
/// paused step resumes, `Stage::ModCombat` can re-run the same tick's
/// `Action::Mod` with `paused = false`; `flags::RESUMED_NOW` suppresses that
/// same-tick re-dispatch from immediately re-pausing.
fn toggle_pause(actor: u32, state_actor: u32, payload: &[u8]) {
    match payload.first().copied().unwrap_or(0) {
        1 => {
            autopause::request(autopause::MANUAL, 0);
        }
        2 => {
            autopause::resume();
        }
        _ => {
            if let Some(before) = ActorState::load(state_actor)
                && before.has(flags::RESUMED_NOW)
            {
                let mut st = before;
                st.set(flags::RESUMED_NOW, false);
                st.store(state_actor, Some(&before));
                return;
            }
            let Some(summary) = host::summary(actor) else {
                return;
            };
            if cmd::combat_until(actor, summary.combat_until_ms)
                == mod_abi::wasm::SIM_ERR_PAUSED_FORBIDDEN
            {
                if let Some(before) = ActorState::load(state_actor) {
                    let mut st = before;
                    st.set(flags::RESUMED_NOW, true);
                    st.store(state_actor, Some(&before));
                }
                autopause::resume();
            } else {
                autopause::request(autopause::MANUAL, 0);
            }
        }
    }
}
