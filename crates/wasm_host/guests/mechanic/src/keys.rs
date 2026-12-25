//! `kjk_on_action`: what the keys of the mod do, for the checks of seats with channels.
//!
//! Each call damages the vehicle a little and keeps what it saw in the component `pressed` of the
//! vehicle. A key that belongs to no seat keeps it with the character who pressed it. A mod with
//! this function has no other component.

use mod_abi::interop::store;
use mod_abi::vehicle::vehicle;

/// `[components.pressed]`
const PRESSED: u32 = 0;
/// How much a call takes from the hull.
const DAMAGE: i32 = -10;

/// # Safety
/// The host calls it with its input and with room for the output.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_on_action(
    input: *const u8,
    input_len: u32,
    output: *mut u8,
    output_len: u32,
) -> i32 {
    // SAFETY: these are the arguments of the host.
    let Some(call) = (unsafe { mod_abi::action_call(input, input_len, output, output_len) }) else {
        return -100;
    };
    let seat = call.seat().unwrap_or_default();
    let about = match call.seat() {
        Some(seat) => seat.craft,
        None => call.ctx().actor,
    };
    let hull = vehicle::read(seat.craft).map_or(0, |craft| craft.hull);
    let is_asked = call.seat().is_some() && vehicle::change_hull(seat.craft, DAMAGE);
    let sum: u32 = call.payload().iter().map(|byte| u32::from(*byte)).sum();

    let mut row = [0; 32];
    if let Err(error) = store::component(PRESSED, about, &mut row) {
        return error;
    }
    let calls = u32::from_le_bytes([row[0], row[1], row[2], row[3]]) + 1;
    let numbers = [
        calls,
        u32::from(call.ctx().tag),
        seat.place,
        sum,
        hull.cast_unsigned(),
        u32::from(is_asked),
    ];
    for (number, into) in numbers.iter().zip(row.chunks_exact_mut(4)) {
        into.copy_from_slice(&number.to_le_bytes());
    }
    row[24..].copy_from_slice(&seat.seat.to_le_bytes());
    match store::set_component(PRESSED, about, &row) {
        Ok(()) => call.finish(),
        Err(error) => error,
    }
}
