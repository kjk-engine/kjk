//! A guest that tries to keep state between calls in a `static`. It sets
//! the counter to 7 in `init_post_load` and adds 1 on every call. Because
//! the host restores the guest's memory before each call, every call sees
//! 7 and makes the factor 1008.

#![no_std]

use kit::output;
use mod_abi::DamageMod;

mod_abi::export_io_buffer!();

static mut COUNTER: u32 = 0;

#[unsafe(no_mangle)]
pub extern "C" fn init_post_load() {
    // SAFETY: the guest runs on one thread.
    unsafe { COUNTER = 7 };
}

/// Sets the damage factor to 1000 plus the counter after adding 1 to it.
///
/// # Safety
/// The host calls it with the I/O buffer's addresses.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_on_damage(_: *const u8, _: u32, out: *mut u8, _: u32) -> i32 {
    let acc: &mut DamageMod = unsafe { output(out) };
    // SAFETY: the guest runs on one thread.
    let counter = unsafe {
        COUNTER += 1;
        COUNTER
    };
    acc.scale_permille = 1000 + counter;
    0
}
