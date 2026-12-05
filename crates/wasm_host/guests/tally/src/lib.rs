//! A guest with the smallest useful status hook, for the approved test
//! `phase2a3_wasm_timing`. It adds the step's milliseconds to the slot's
//! third number and changes nothing else. The test runs a native hook that
//! does the same, so the two worlds must end with the same hash.

#![no_std]

use kit::{output, read};
use mod_abi::LastingView;

mod_abi::export_io_buffer!();

#[unsafe(no_mangle)]
pub extern "C" fn init_post_load() {}

/// Adds `dt_ms` to the slot's third number.
///
/// # Safety
/// The host calls it with the I/O buffer's addresses.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_tick(input: *const u8, _: u32, out: *mut u8, _: u32) -> i32 {
    let dt_ms: u32 = unsafe { read(input) };
    let slot: &mut LastingView = unsafe { output(out) };
    slot.third = slot.third.wrapping_add(dt_ms);
    0
}
