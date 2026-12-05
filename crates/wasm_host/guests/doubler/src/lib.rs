//! A guest that offers all five hooks. Each hook doubles a number of its
//! input or its output, so a test can tell from the output that the guest
//! read every field where the host wrote it.

#![no_std]

use core::mem::size_of;

use kit::{output, read};
use mod_abi::{
    AiView, CastCtx, CmdKind, DamageCtx, DamageMod, EffectCmd, EffectCmds, LastingView, MoveActor,
    MoveMod, StatusRequest, TacticBid, TacticBids,
};

mod_abi::export_io_buffer!();

#[unsafe(no_mangle)]
pub extern "C" fn init_post_load() {}

/// Doubles the damage. When the target has running effects, asks for a
/// status that copies the first effect's power row, lasts the hit's damage
/// in milliseconds, and has the number of effects as its amount.
///
/// # Safety
/// The host calls it with the I/O buffer's addresses.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_on_damage(input: *const u8, len: u32, out: *mut u8, _: u32) -> i32 {
    let ctx: DamageCtx = unsafe { read(input) };
    let effects = (len as usize - size_of::<DamageCtx>()) / size_of::<LastingView>();
    let acc: &mut DamageMod = unsafe { output(out) };
    acc.scale_percent(200);
    if effects > 0 {
        let first: LastingView = unsafe { read(input.add(size_of::<DamageCtx>())) };
        acc.request(StatusRequest {
            duration_ms: ctx.damage as u32,
            spell: first.spell,
            amount: effects as i16,
            modifies: first.modifies,
            of: first.of,
            wanted: 0,
        });
    }
    0
}

/// For every entry of the step, doubles the slot's amount, takes twice the
/// step's milliseconds from the bearer's vitality, adds the slot's third
/// number and the bearer's ID to its Force points, and sets the third number
/// to the step's end in milliseconds, modulo 100,000. It also writes over
/// the entry's bearer and reserved number, which the host ignores.
///
/// # Safety
/// The host calls it with the I/O buffer's addresses.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_tick(input: *const u8, _: u32, out: *mut u8, _: u32) -> i32 {
    let call = unsafe { mod_abi::wasm::status_call(input, out) };
    for (entry, delta) in call.entries.iter_mut().zip(call.out.iter_mut()) {
        let slot = &mut entry.slot;
        slot.amount = slot.amount.saturating_mul(2);
        delta.vitality -= 2 * call.dt_ms as i32;
        delta.force_points += (slot.third as i32).wrapping_add(entry.bearer as i32);
        slot.third = (call.now_ms % 100_000) as u32;
        entry.bearer = 0xDEAD;
        entry.reserved = 7;
    }
    0
}

/// Deals twice the power's row in damage to each character the cast
/// caught.
///
/// # Safety
/// The host calls it with the I/O buffer's addresses.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_apply(input: *const u8, _: u32, out: *mut u8, _: u32) -> i32 {
    let ctx: CastCtx = unsafe { read(input) };
    let cmds: &mut EffectCmds = unsafe { output(out) };
    for who in ctx.caught() {
        cmds.push(EffectCmd {
            amount: 2 * i32::from(ctx.row),
            damage_type: 1,
            ..EffectCmd::new(CmdKind::Damage, *who)
        });
    }
    0
}

/// Bids for the first power row running on each foe the chooser sees. The
/// score is twice the foe's vitality in thousandths plus the milliseconds
/// left of that row's effects. A score above 1000 is lowered to 1000 by the
/// host. The tag is the foe's ID in the low byte and its status bits in the
/// high byte.
///
/// # Safety
/// The host calls it with the I/O buffer's addresses.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_score(input: *const u8, _: u32, out: *mut u8, _: u32) -> i32 {
    let view: AiView = unsafe { read(input) };
    let bids: &mut TacticBids = unsafe { output(out) };
    for seen in view.seen().iter().filter(|seen| seen.foe == 1) {
        if let Some(row) = seen.spells().first() {
            bids.push(TacticBid {
                score_permille: 2 * u32::from(seen.vitality_permille) + seen.spells_left_ms[0],
                row: *row,
                tag: seen.id as u16 | seen.statuses << 8,
            });
        }
    }
    0
}

/// Doubles the move's damage, and sets its swing time from the base style
/// and the stance set.
///
/// # Safety
/// The host calls it with the I/O buffer's addresses.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_eval_move(input: *const u8, _: u32, out: *mut u8, _: u32) -> i32 {
    let actor: MoveActor = unsafe { read(input) };
    let factors: &mut MoveMod = unsafe { output(out) };
    factors.damage_permille *= 2;
    factors.swing_time_permille = 900 + 10 * u32::from(actor.style) + u32::from(actor.stance_set);
    factors.block_cost_permille += u32::from(actor.saber_move);
    0
}
