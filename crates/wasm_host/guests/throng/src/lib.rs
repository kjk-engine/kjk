//! A guest that many mods of one profile use at the same time, for the check of 50 mods that
//! work with factions and characters (`session::throng_probes`). Each mod names other hooks of it
//! in its manifest.
//!
//! `kjk_on_event` hears `test.mark` and `test.move`. For the first one it gives its component
//! `mark` to every character near the first actor. For the second one it raises the fame of the
//! first actor by one, and asks for a move of the two actors. `kjk_actor_tick` reads a quarter of
//! the marked characters in each tick, because a call has not enough fuel for 47 of them. It
//! counts in the component how often it read a character.

#![no_std]

// The guests' panic handler.
use kit as _;

use mod_abi::campaign::{Owner, name_number};
use mod_abi::faction::faction;
use mod_abi::interact::interact::{self, Move};
use mod_abi::interact::{MOST_NEAR, PairFacing, actors, hold_flags};
use mod_abi::interop::{Event, store};

mod_abi::export_io_buffer!();

#[unsafe(no_mangle)]
pub extern "C" fn init_post_load() {}

/// The only component of the mod, `[components.mark]`.
const MARK: u32 = 0;
/// The faction that all mods of the check change.
const TOWN: u64 = name_number("kjk.kotor:faction/neutral");
/// What the function gives back when the host refused something that it always allows.
const REFUSED: i32 = -100;

fn mark(actor: u32) -> Result<(), i32> {
    let mut near = [0; MOST_NEAR];
    for who in interact::near(actor, 50.0, &mut near)? {
        store::set_component(MARK, *who, &[0; 4])?;
    }
    store::set_component(MARK, actor, &[0; 4])
}

fn move_both(actor: u32, target: u32) -> Result<(), i32> {
    faction::add_fame(Owner::Holder(actor), TOWN, 1)?;
    interact::begin(&Move {
        actor,
        target,
        offset_m: [-0.9, 0.0, 0.0],
        facing: PairFacing::SameWay,
        duration_ms: 200,
        animations: ["ja:BOTH_KYLE_PA_1", "ja:BOTH_PLAYER_PA_1"],
        flags: hold_flags::LOCK_MOVE | hold_flags::LOCK_TURN,
    })
}

fn heard(event: &Event<'_>) -> Result<(), i32> {
    match (event.topic, event.actors()) {
        ("test.mark", [Some(actor), _]) => mark(actor),
        ("test.move", [Some(actor), Some(target)]) => move_both(actor, target),
        _ => Ok(()),
    }
}

/// # Safety
/// The host calls it with the event at `input`, which has `input_len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_on_event(input: *const u8, input_len: u32, _: *mut u8, _: u32) -> i32 {
    // SAFETY: the host wrote `input_len` bytes at `input`.
    let input = unsafe { core::slice::from_raw_parts(input, input_len as usize) };
    match Event::read(input).map(|event| heard(&event)) {
        Some(Ok(())) => 0,
        Some(Err(error)) => error,
        None => REFUSED,
    }
}

/// The function reads each character once in so many ticks.
const TICKS_OF_LOOK: u64 = 4;

/// Reads a character, and counts that in its component.
fn look(who: u32) -> Result<(), i32> {
    let state = interact::state_of(who)?.ok_or(REFUSED)?;
    let regard = faction::regard(who, who)?.ok_or(REFUSED)?;
    let fame = faction::reputation(Owner::Holder(who), TOWN)?.0;
    let mut row = [0; 4];
    store::component(MARK, who, &mut row)?;
    let is_read = state.most_vitality > 0 && regard as u8 != u8::MAX && fame <= 1_000;
    let count = u32::from_le_bytes(row) + u32::from(is_read);
    store::set_component(MARK, who, &count.to_le_bytes())
}

/// # Safety
/// The host calls it with its input.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_actor_tick(input: *const u8, _: u32, _: *mut u8, _: u32) -> i32 {
    // SAFETY: this is the argument of the host.
    let actors = unsafe { actors(input) };
    let tick = actors.ctx.tick;
    let is_next = |who: u32| (u64::from(who) + tick).is_multiple_of(TICKS_OF_LOOK);
    for row in actors.rows.iter().filter(|row| is_next(row.who)) {
        if let Err(error) = look(row.who) {
            return error;
        }
    }
    0
}
