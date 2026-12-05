//! A guest whose damage hook never returns, so that its call runs out of
//! fuel. Its lightsaber move hook returns the status 3, which the host
//! treats as a fault.

#![no_std]

use kit::output;
use mod_abi::{DamageMod, MoveMod};

mod_abi::export_io_buffer!();

#[unsafe(no_mangle)]
pub extern "C" fn init_post_load() {}

/// Loops forever, reading the input's first byte each time.
///
/// # Safety
/// The host calls it with the I/O buffer's addresses.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_on_damage(input: *const u8, _: u32, out: *mut u8, _: u32) -> i32 {
    let acc: &mut DamageMod = unsafe { output(out) };
    loop {
        // SAFETY: the input has at least one byte.
        let byte = unsafe { core::ptr::read_volatile(input) };
        acc.scale_permille = acc.scale_permille.wrapping_add(u32::from(byte));
    }
}

/// Changes the output and then reports a failure.
///
/// # Safety
/// The host calls it with the I/O buffer's addresses.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_eval_move(_: *const u8, _: u32, out: *mut u8, _: u32) -> i32 {
    let factors: &mut MoveMod = unsafe { output(out) };
    factors.damage_permille = 1;
    3
}
