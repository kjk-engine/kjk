//! What every test guest needs: a panic handler, and reading and writing
//! the hooks' values in the I/O buffer.

#![no_std]

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
}

/// The value of type `T` at `at`.
///
/// # Safety
/// `at` must point to the bytes of a valid `T`, aligned for `T`. The host
/// writes each input there.
pub unsafe fn read<T>(at: *const u8) -> T {
    unsafe { at.cast::<T>().read() }
}

/// The value of type `T` at `at`, to change in place.
///
/// # Safety
/// `at` must point to the bytes of a valid `T`, aligned for `T`, that
/// nothing else refers to. The host writes each output there.
pub unsafe fn output<'a, T>(at: *mut u8) -> &'a mut T {
    unsafe { &mut *at.cast::<T>() }
}
