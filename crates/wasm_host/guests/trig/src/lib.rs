//! A guest that does float math with the trig imports and with `+ - * /`,
//! and writes the bits of each result into the commands of its power hook. One result is the NaN of 0 divided by 0,
//! whose bits differ between processors unless the host canonicalizes NaNs.

#![no_std]

use kit::{output, read};
use mod_abi::wasm::host::{atan2_deg, sin_cos, sin_cos_deg};
use mod_abi::{CastCtx, CmdKind, EffectCmd, EffectCmds};

mod_abi::export_io_buffer!();

#[unsafe(no_mangle)]
pub extern "C" fn init_post_load() {}

/// Writes nine float results as bits, three in each of three commands on
/// the caster.
///
/// # Safety
/// The host calls it with the I/O buffer's addresses.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_apply(input: *const u8, _: u32, out: *mut u8, _: u32) -> i32 {
    let ctx: CastCtx = unsafe { read(input) };
    let [x, y, z] = ctx.at;
    let angle = atan2_deg(y, x);
    let (sin, cos) = sin_cos_deg(angle + f32::from(ctx.row));
    let (sin_z, cos_z) = sin_cos(z);
    let distance = x * x + y * y - z / 7.0;
    let nan = (x * 0.0) / (y * 0.0);
    let results = [
        angle,
        sin,
        cos,
        sin_z,
        cos_z,
        distance,
        nan,
        nan * distance,
        distance / 3.0,
    ];
    let cmds: &mut EffectCmds = unsafe { output(out) };
    for three in results.chunks(3) {
        cmds.push(EffectCmd {
            amount: three[0].to_bits() as i32,
            duration_ms: three[1].to_bits(),
            id: three[2].to_bits(),
            ..EffectCmd::new(CmdKind::AddLasting, ctx.caster)
        });
    }
    0
}
