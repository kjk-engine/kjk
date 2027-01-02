//! The part function `stealth` of the stealth field.
//!
//! `kjk_part_tick` runs for each stealth field in the game, five times in a second and also when
//! a field begins or ends. While the field is up, the function lowers the ship's signature and
//! its shields. It does that again on each turn, for a little longer than the time until the next
//! one. So the ship is as before soon after the part breaks or somebody takes it out.
//!
//! `kjk_on_event` hears of hits on ships whose field is up. A hit makes the field flicker.

#![no_std]

use mod_abi::interop::{Event, method, store};
use mod_abi::vehicle::{PartRow, part_state, parts, stat, vehicle};

mod_abi::export_io_buffer!();

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
}

/// The host calls it once when it loads the module. This module has nothing to prepare.
#[unsafe(no_mangle)]
pub extern "C" fn init_post_load() {}

/// `[vehicle.parts.stealth]`. It is also the key of what the field changes about the ship.
const STEALTH: u32 = method("stealth");
/// The only component of the mod, `[components.field]`.
const FIELD: u32 = 0;
/// How long a change lasts, in milliseconds. A turn comes every 200 ms.
const LASTS_MS: u32 = 500;
/// How much the field lowers the signature, in thousandths, and how much while it flickers.
const HIDES: i32 = -950;
const FLICKERS: i32 = -400;
/// How long the field flickers after a hit, in milliseconds.
const FLICKER_MS: u64 = 3_000;
/// A ship with a field has no shields.
const NO_SHIELDS: i32 = -1_000;

/// What a function of the module gives back when the ship could not be changed.
const REFUSED: i32 = -100;

/// Changes the signature and the shields of a ship. 0 for both ends what the field did.
fn change(craft: u32, signature: i32, shield: i32) -> Result<(), i32> {
    let changes = [(stat::SIGNATURE, signature), (stat::SHIELD, shield)];
    for (stat, thousandths) in changes {
        if !vehicle::change_stat(craft, STEALTH, stat, thousandths, LASTS_MS) {
            return Err(REFUSED);
        }
    }
    Ok(())
}

/// The work for one stealth field.
fn work(part: &PartRow, now_ms: u64) -> Result<(), i32> {
    if !part.is(part_state::ACTIVE | part_state::WORKS) {
        // The field is down, or the part broke.
        if store::remove_component(FIELD, part.craft)? {
            change(part.craft, 0, 0)?;
        }
        return Ok(());
    }
    let mut until = [0; 8];
    if store::component(FIELD, part.craft, &mut until)?.is_none() {
        store::set_component(FIELD, part.craft, &until)?;
    }
    let is_hit = now_ms < u64::from_le_bytes(until);
    change(
        part.craft,
        if is_hit { FLICKERS } else { HIDES },
        NO_SHIELDS,
    )
}

/// # Safety
/// The host calls it with its input.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_part_tick(input: *const u8, _: u32, _: *mut u8, _: u32) -> i32 {
    // SAFETY: this is the argument of the host.
    let parts = unsafe { parts(input) };
    for part in parts.rows.iter().filter(|part| part.hook == STEALTH) {
        if let Err(error) = work(part, parts.ctx.now_ms) {
            return error;
        }
    }
    0
}

/// # Safety
/// The host calls it with the event at `input`, which has `input_len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_on_event(input: *const u8, input_len: u32, _: *mut u8, _: u32) -> i32 {
    // SAFETY: the host wrote `input_len` bytes at `input`.
    let input = unsafe { core::slice::from_raw_parts(input, input_len as usize) };
    let Some(event) = Event::read(input) else {
        return REFUSED;
    };
    // The first one is the ship that was hit, and the second one is the ship that fired. The
    // host also calls when only the second one has a field.
    let [Some(craft), _] = event.actors() else {
        return 0;
    };
    let mut until = [0; 8];
    match store::component(FIELD, craft, &mut until) {
        Ok(Some(_)) => {}
        Ok(None) => return 0,
        Err(error) => return error,
    }
    let until = event.ctx.now_ms + FLICKER_MS;
    match store::set_component(FIELD, craft, &until.to_le_bytes()) {
        Ok(()) => 0,
        Err(error) => error,
    }
}
