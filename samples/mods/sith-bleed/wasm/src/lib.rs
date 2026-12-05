//! Sith Bleed's lightsaber damage hook. A lightsaber hit on a target that
//! bleeds deals `saber_bonus` percent more damage. The target bleeds while
//! a lasting effect of the power's row runs on it.
//!
//! `mod.toml` asks the host for two init numbers (`docs/WASM.md`): the
//! rule `mods.sith-bleed.saber_bonus`, and the row of `SITH_BLEED` in the
//! merged `spells.2da`. The row is not fixed, because a mod loaded before
//! this one may add rows to the same table.

#![no_std]

use core::mem::size_of;

use mod_abi::{DamageCtx, DamageMod, DeliveryKind, LastingView};

mod_abi::export_io_buffer!();

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
}

/// The row that no lasting effect has. A row the host did not find is
/// stored as this.
const NO_ROW: u32 = u32::MAX;

/// The lightsaber bonus in percent, from the rule `saber_bonus`.
static mut BONUS_PERCENT: u32 = 0;

/// The power's row in `spells.2da`.
static mut ROW: u32 = NO_ROW;

/// Reads the two init numbers into the statics. A number the host could
/// not find is NaN, and leaves its static as it is: no bonus, or no row.
#[unsafe(no_mangle)]
pub extern "C" fn init_post_load() {
    let mut numbers = kjk_init_numbers();
    let bonus = numbers.next().unwrap_or(f64::NAN);
    let row = numbers.next().unwrap_or(f64::NAN);
    // SAFETY: the guest runs on one thread, and nothing else refers to the
    // statics while it runs.
    unsafe {
        if (0.0..=1000.0).contains(&bonus) {
            BONUS_PERCENT = bonus as u32;
        }
        if (0.0..f64::from(u16::MAX)).contains(&row) {
            ROW = row as u32;
        }
    }
}

/// Adds the bonus to a lightsaber hit on a target with a running lasting
/// effect of the power's row.
///
/// # Safety
/// The host calls it with the I/O buffer's addresses: a `DamageCtx`
/// followed by the target's `LastingView`s at `input`, and a `DamageMod`
/// at `output`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_on_damage(input: *const u8, len: u32, output: *mut u8, _: u32) -> i32 {
    // SAFETY: the host wrote a `DamageCtx` at `input`, aligned to 8.
    let ctx: DamageCtx = unsafe { input.cast::<DamageCtx>().read() };
    if ctx.delivery != DeliveryKind::Lightsaber {
        return 0;
    }
    // SAFETY: the statics are only written by `init_post_load`.
    let (bonus, row) = unsafe { (BONUS_PERCENT, ROW) };
    let count = (len as usize).saturating_sub(size_of::<DamageCtx>()) / size_of::<LastingView>();
    let bleeds = (0..count).any(|index| {
        let at = size_of::<DamageCtx>() + index * size_of::<LastingView>();
        // SAFETY: the host wrote `count` `LastingView`s after the context.
        let lasting: LastingView = unsafe { input.add(at).cast::<LastingView>().read() };
        u32::from(lasting.spell) == row
    });
    if bleeds {
        // SAFETY: the host wrote a `DamageMod` at `output`, aligned to 8,
        // and nothing else refers to it.
        let acc = unsafe { &mut *output.cast::<DamageMod>() };
        acc.scale_percent(100 + bonus);
    }
    0
}
