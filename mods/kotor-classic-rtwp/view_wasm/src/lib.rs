//! The client side of classic KOTOR combat, as a View ABI v3 module.
//!
//! While the mode is on, the module frees the mouse cursor and shows
//! KOTOR's cursor pictures over what lies under it. A left click on a
//! hostile character queues an attack on it, and a left click on the ground
//! walks the leader there. Right-click, scroll-wheel, arrow buttons, and
//! Xbox-style gamepad inputs cycle the floating target block and action bar
//! slots and queue or cancel actions even while paused.
//!
//! While the mode is off, the host keeps the stock locked cursor and clears
//! the module's HUD values, so the module does nothing.

#![no_std]

mod controls;
mod cursor_pick;
mod hud_vm;
mod icons;

use mod_abi::view::{frame_flags, host};

mod_abi::export_view_mod!();

#[unsafe(no_mangle)]
pub extern "C" fn kjk_view_init() {
    controls::reset();
    hud_vm::reset();
}

#[unsafe(no_mangle)]
pub extern "C" fn kjk_view_frame() {
    let Some(frame) = host::read_frame_info_checked() else {
        return;
    };
    if frame.flags & frame_flags::MODE_ACTIVE == 0 {
        controls::reset();
        hud_vm::reset();
        return;
    }
    let pointer = cursor_pick::update();
    controls::update(&frame, pointer.as_ref());
    cursor_pick::update_reticle(&frame, pointer.as_ref(), controls::soft_target());
    hud_vm::update(&frame);
}

#[cfg(target_arch = "wasm32")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
}
