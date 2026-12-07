//! Sith Bleed's damage and component-tick hooks.
//!
//! When the impact script's `EffectDamage(4, DAMAGE_TYPE_UNIVERSAL)` lands on
//! a target that failed its Fortitude save, `kjk_on_damage` attaches the
//! 8-byte synced `[components.bleed]` row `(start_ms: u32, end_ms: u32)`.
//! Each step, `kjk_component_tick` deals 4 damage whenever a whole second has
//! elapsed since `start_ms` and removes the row once `now_ms >= end_ms`.
//! While a target carries a live `[components.bleed]` row, lightsaber hits
//! against it deal `saber_bonus` percent more damage.
//!
//! `mod.toml` asks the host for two init numbers (`docs/WASM.md`): the
//! rule `mods.sith-bleed.saber_bonus`, and the row of `SITH_BLEED` in the
//! merged `spells.2da`.

#![no_std]

use core::mem::size_of;

use mod_abi::wasm::{
    COMP_FLAG_REMOVE, ComponentRowHeader, ComponentStep, component_deltas_offset,
};
use mod_abi::{
    COMP_WRITE_SET, DamageCtx, DamageMod, DeliveryKind, SourceKind, StatDelta, damage_comp,
    push_damage_comp_write, read_u32_le, write_u32_le,
};

mod_abi::export_io_buffer!();

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
}

/// The row that no spell has. A row the host did not find is stored as this.
const NO_ROW: u32 = u32::MAX;

/// Local component index of `[components.bleed]`.
const COMP_BLEED: u16 = 0;

/// Duration of the bleed in milliseconds (12 seconds).
const BLEED_DURATION_MS: u64 = 12_000;

/// Interval between bleed damage ticks in milliseconds (1 second).
const BLEED_PERIOD_MS: u64 = 1_000;

/// Vitality lost per bleed tick, in hundredths of a point (4 HP).
const BLEED_TICK_VITALITY: i32 = -400;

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

/// Attaches `[components.bleed]` when the Force Bleed impact script deals its
/// initial hit, and adds `saber_bonus` percent to lightsaber hits on targets
/// carrying a live `[components.bleed]` component.
///
/// # Safety
/// The host calls it with the I/O buffer's addresses: a `DamageCtx`, the
/// target's `LastingView`s, and this mod's component rows at `input`, and a
/// `DamageMod` followed by the component write trailer at `output`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_on_damage(
    input: *const u8,
    len: u32,
    output: *mut u8,
    output_len: u32,
) -> i32 {
    // SAFETY: the host wrote a `DamageCtx` at `input`, aligned to 8.
    let ctx: DamageCtx = unsafe { input.cast::<DamageCtx>().read() };
    // SAFETY: the statics are only written by `init_post_load`.
    let (bonus, row) = unsafe { (BONUS_PERCENT, ROW) };

    if ctx.source == SourceKind::Script && u32::from(ctx.spell) == row {
        let mut buf = [0u8; 8];
        let start_ms = ctx.now_ms as u32;
        let end_ms = ctx.now_ms.saturating_add(BLEED_DURATION_MS) as u32;
        write_u32_le(&mut buf, 0, start_ms);
        write_u32_le(&mut buf, 4, end_ms);
        // SAFETY: `output` and `output_len` come from the host.
        unsafe {
            push_damage_comp_write(output, output_len, COMP_BLEED, COMP_WRITE_SET, &buf);
        }
        return 0;
    }

    if ctx.delivery != DeliveryKind::Lightsaber {
        return 0;
    }

    // SAFETY: `input` and `len` come from the host.
    let bleeds = unsafe { damage_comp(input, len, &ctx, ctx.target, COMP_BLEED) }
        .and_then(|bytes| read_u32_le(bytes, 4))
        .is_some_and(|end_ms| ctx.now_ms < u64::from(end_ms));
    if bleeds {
        // SAFETY: the host wrote a `DamageMod` at `output`, aligned to 8,
        // and nothing else refers to it.
        let acc = unsafe { &mut *output.cast::<DamageMod>() };
        acc.scale_percent(100 + bonus);
    }
    0
}

/// Ticks `[components.bleed]` rows once per step on the host: deals 4 damage
/// each time a whole second has passed since `start_ms`, and removes the row
/// once `now_ms >= end_ms`.
///
/// # Safety
/// The host calls it with a `ComponentStep` at `input`, and `step.count`
/// `(ComponentRowHeader, [u8; stride])` entries followed by `step.count`
/// `StatDelta`s at `output`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_component_tick(
    input: *const u8,
    _len: u32,
    output: *mut u8,
    output_len: u32,
) -> i32 {
    // SAFETY: the host wrote a `ComponentStep` at `input`, aligned to 8.
    let step: ComponentStep = unsafe { input.cast::<ComponentStep>().read() };
    if step.comp_index != COMP_BLEED || step.stride < 8 {
        return 0;
    }
    let count = usize::from(step.count);
    let stride = usize::from(step.stride);
    let hdr_size = size_of::<ComponentRowHeader>();
    let row_slot = hdr_size + stride;
    let deltas_at = component_deltas_offset(count, stride);
    let need = deltas_at + count * size_of::<StatDelta>();
    if need > output_len as usize {
        return 0;
    }
    let prev_now = step.now_ms.saturating_sub(u64::from(step.dt_ms));
    for i in 0..count {
        let base = i * row_slot;
        // SAFETY: bounds verified by `need <= output_len`.
        let hdr = unsafe { &mut *output.add(base).cast::<ComponentRowHeader>() };
        let data = unsafe { core::slice::from_raw_parts(output.add(base + hdr_size), 8) };
        let (Some(start_ms), Some(end_ms)) = (read_u32_le(data, 0), read_u32_le(data, 4)) else {
            continue;
        };
        let start = u64::from(start_ms);
        let end = u64::from(end_ms);
        if step.now_ms >= end {
            hdr.flags |= COMP_FLAG_REMOVE;
            continue;
        }
        if step.now_ms > start {
            let cur_sec = (step.now_ms - start) / BLEED_PERIOD_MS;
            let prev_sec = prev_now.saturating_sub(start) / BLEED_PERIOD_MS;
            if cur_sec > prev_sec {
                let delta_off = deltas_at + i * size_of::<StatDelta>();
                // SAFETY: `delta_off + size_of::<StatDelta>() <= need <= output_len`.
                let delta = unsafe { &mut *output.add(delta_off).cast::<StatDelta>() };
                delta.vitality = BLEED_TICK_VITALITY;
            }
        }
    }
    0
}
