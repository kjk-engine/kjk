//! A guest with the smallest useful status hook, for the approved test
//! `phase2a3_wasm_timing`. For every entry of the step it adds the step's
//! milliseconds to the slot's third number and changes nothing else. The
//! test runs a native hook that does the same, so the two worlds must end
//! with the same hash.

#![no_std]

// The guests' panic handler.
use kit as _;

mod_abi::export_io_buffer!();

#[unsafe(no_mangle)]
pub extern "C" fn init_post_load() {}

/// Adds the step's milliseconds to each entry's third number.
///
/// # Safety
/// The host calls it with the I/O buffer's addresses.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_tick(input: *const u8, _: u32, out: *mut u8, _: u32) -> i32 {
    let call = unsafe { mod_abi::wasm::status_call(input, out) };
    for entry in call.entries.iter_mut() {
        entry.slot.third = entry.slot.third.wrapping_add(call.dt_ms);
    }
    0
}
