//! The code of the mod. kjk calls `kjk_on_damage` for every hit, and this mod
//! makes lightsabers deal 10% more damage.
//!
//! The code runs inside kjk's sandbox. It cannot read files, use the network or
//! see the clock. It uses no crate, so that the folder has everything that it
//! needs. `docs/modding-sdk/tier3-spec.md` in kjk's source describes every hook
//! and the crate `mod_abi`, which has the same types with more helpers.
#![no_std]

/// The damage of a lightsaber in percent. 100 changes nothing.
const LIGHTSABER_PERCENT: u32 = 110;

/// `DamageCtx::delivery` of a hit with a lightsaber. 1 is a fist, 3 is a sword
/// and 5 is a blaster.
const LIGHTSABER: u8 = 4;

/// Where `delivery` is in the data about the hit, in bytes.
const DELIVERY: usize = 23;

/// kjk calls this for every hit. `input` has the data about the hit. `output`
/// starts with the factor for the damage, and 1000 is the whole damage.
#[unsafe(no_mangle)]
pub extern "C" fn kjk_on_damage(
    input: *const u8,
    _input_len: u32,
    output: *mut u8,
    _output_len: u32,
) -> i32 {
    // SAFETY: kjk passes the addresses of its two buffers, which are large
    // enough for the data about a hit and for the answer.
    unsafe {
        if *input.add(DELIVERY) == LIGHTSABER {
            let factor = output.cast::<u32>();
            *factor = *factor * LIGHTSABER_PERCENT / 100;
        }
    }
    0
}

/// kjk runs this once after it loads the mod.
#[unsafe(no_mangle)]
pub extern "C" fn init_post_load() {}

/// The version of the contract between kjk and the mod.
#[unsafe(no_mangle)]
pub extern "C" fn kjk_abi_version() -> u32 {
    {{ABI}}
}

/// The memory that kjk writes the data of each call into.
#[repr(C, align(16))]
struct Buffer(core::cell::UnsafeCell<[u8; {{IO_BYTES}}]>);

// SAFETY: a mod has one thread, and kjk uses the buffer only between calls.
unsafe impl Sync for Buffer {}

static BUFFER: Buffer = Buffer(core::cell::UnsafeCell::new([0; {{IO_BYTES}}]));

#[unsafe(no_mangle)]
pub extern "C" fn io_buffer() -> *mut u8 {
    BUFFER.0.get().cast()
}

#[panic_handler]
fn stop(_: &core::panic::PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
}
