//! Classic KOTOR combat with real time and pause, as a Sim ABI v7 module.
//!
//! The module replaces the engine's combat actions and combat AI while its
//! mode is on. Each character fights in 3-second rounds with d20 rolls, and
//! the player can queue up to 4 actions per character, also while the game
//! is paused. The mode can be switched on and off in the middle of a fight.
//!
//! The host resets the module's memory before every call, so the module
//! keeps everything that must last in its two components (`state.rs`).
//! Every random number comes from the host's `rng_next_u32`.

#![no_std]

mod actions;
mod ai_bridge;
mod autopause;
mod cmd;
mod d20;
mod feats;
mod forms_tsl;
mod host;
mod queue;
mod rounds;
mod state;

use mod_abi::NO_ID;
use mod_abi::sim_v7::{
    CombatStepCtx, CombatantEntry, ModeChangeCtx, combat_ctx_flags, combatant_flags,
    mode_change_flags, relation,
};

use crate::autopause::{Pending, Triggers};
use crate::rounds::Cx;
use crate::state::{ActorState, flags};

mod_abi::export_io_buffer!();

/// The numbers of `rules/rtwp.toml`, in the order of `[wasm].rules`.
#[derive(Clone, Copy)]
pub struct Rules {
    pub round_ms: u64,
    pub stagger_ms: u64,
    pub combat_hold_ms: u64,
    pub sighted_cm: i32,
    /// The most attacks in one round, in KOTOR and in KOTOR 2.
    pub apr_cap: [u8; 2],
    pub max_blow: i32,
}

static mut RULES: Rules = Rules {
    round_ms: 3000,
    stagger_ms: 1500,
    combat_hold_ms: 8000,
    sighted_cm: 2000,
    apr_cap: [5, 6],
    max_blow: 999,
};

/// The rules the module runs with.
pub fn rules() -> Rules {
    // SAFETY: the guest runs on one thread, and only `init_post_load`
    // writes the rules.
    unsafe { (&raw const RULES).read() }
}

/// The most characters the module handles in one area.
const MOST_COMBATANTS: usize = 64;

#[unsafe(no_mangle)]
pub extern "C" fn init_post_load() {
    let mut numbers = [f64::NAN; 7];
    for (slot, value) in numbers.iter_mut().zip(kjk_init_numbers()) {
        *slot = value;
    }
    // A number that is missing or out of its range keeps the default.
    let pick = |i: usize, least: f64, most: f64, default: f64| {
        let n = numbers[i];
        if n.is_finite() && (least..=most).contains(&n) {
            n
        } else {
            default
        }
    };
    let rules = Rules {
        round_ms: pick(0, 500.0, 60_000.0, 3000.0) as u64,
        stagger_ms: pick(1, 0.0, 30_000.0, 1500.0) as u64,
        combat_hold_ms: pick(2, 0.0, 600_000.0, 8000.0) as u64,
        sighted_cm: (pick(3, 0.0, 200.0, 20.0) * 100.0) as i32,
        apr_cap: [pick(4, 1.0, 6.0, 5.0) as u8, pick(5, 1.0, 6.0, 6.0) as u8],
        max_blow: pick(6, 1.0, 100_000.0, 999.0) as i32,
    };
    // SAFETY: the guest runs on one thread.
    unsafe { RULES = rules };
}

/// Every character of the area, with its side bits.
fn combatants(out: &mut [(u32, u16); MOST_COMBATANTS]) -> &[(u32, u16)] {
    let mut entries = [CombatantEntry::default(); MOST_COMBATANTS];
    let n = host::combatants(&mut entries);
    for (pair, entry) in out.iter_mut().zip(&entries[..n]) {
        *pair = (entry.entity_id, entry.side_flags);
    }
    &out[..n]
}

/// Whether the character takes part in classic combat: a living party
/// member or a living character hostile to the party.
fn fights(side: u16) -> bool {
    side & combatant_flags::ALIVE != 0
        && side & (combatant_flags::PARTY | combatant_flags::HOSTILE) != 0
}

/// Returns an actor ID that holds an `rtwp_actor` component row while classic
/// combat is active (fast path checks `actor` first), or `None` when the mode
/// is off.
pub fn mode_active_actor(actor: u32) -> Option<u32> {
    if ActorState::load(actor).is_some() {
        return Some(actor);
    }
    let mut list = [(NO_ID, 0); MOST_COMBATANTS];
    combatants(&mut list)
        .iter()
        .find_map(|&(id, _)| ActorState::load(id).map(|_| id))
}

/// Runs one step of classic combat.
///
/// # Safety
/// The host calls it with the address of a `CombatStepCtx`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_combat_tick(ctx: *const u8, _dt_ms: i32) -> i32 {
    // SAFETY: the host wrote the context at this address.
    let ctx = unsafe { ctx.cast::<CombatStepCtx>().read_unaligned() };
    let cx = Cx {
        now: ctx.now_ms,
        game: ctx.game.min(1),
        difficulty: ctx.difficulty,
        party_pct: ctx.party_damage_pct,
        enemy_pct: ctx.enemy_damage_pct,
        in_combat: ctx.flags & combat_ctx_flags::IN_COMBAT != 0,
        triggers: Triggers::read(),
        auto_requeue: host::setting_bool("auto_requeue", true),
        full_log: !host::setting_is("combat_log", "brief"),
        crit_stun_dc_base: host::setting_int("crit_stun_dc_base", 0).clamp(0, 20),
    };
    let mut list = [(NO_ID, 0); MOST_COMBATANTS];
    let others = combatants(&mut list);
    // A character who joined the fight after the mode turned on gets its
    // row now.
    for &(id, side) in others {
        if fights(side) && ActorState::load(id).is_none() {
            ActorState::new(cx.game).store(id, None);
        }
    }
    let mut pause = Pending::default();
    for &(id, side) in others {
        rounds::tick_actor(&cx, id, side, others, &mut pause);
    }
    pause.emit();
    0
}

/// Turns classic combat on or off, also in the middle of a fight.
///
/// When the mode turns on, each fighting character gets its row. A party
/// member keeps the target it had, and keeps attacking it. A hostile
/// character the party can already see does not pause the game again, and
/// neither does a party member who already has 25% or less of its vitality.
/// Every character may start its first round at once.
///
/// When the mode turns off, the module removes its rows and ends any active
/// pause so switching back to real-time combat never leaves the game stuck
/// paused. The host removes the module's navigation goals and round
/// modifiers by itself.
///
/// # Safety
/// The host calls it with the address of a `ModeChangeCtx`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_on_mode_change(ctx: *const u8, is_active: i32) -> i32 {
    // SAFETY: the host wrote the context at this address.
    let ctx = unsafe { ctx.cast::<ModeChangeCtx>().read_unaligned() };
    let mut list = [(NO_ID, 0); MOST_COMBATANTS];
    let others = combatants(&mut list);
    for &(id, side) in others {
        if is_active == 0 {
            ActorState::remove(id);
        } else if fights(side) {
            switch_on(&ctx, id, side, others);
        }
    }
    if is_active == 0 && ctx.flags & mode_change_flags::PAUSED != 0 {
        autopause::resume();
    }
    0
}

fn switch_on(ctx: &ModeChangeCtx, id: u32, side: u16, others: &[(u32, u16)]) {
    let mut st = ActorState::new(ctx.game.min(1));
    st.next_round_ms = ctx.now_ms;
    if side & combatant_flags::PARTY != 0
        && let Some(summary) = host::summary(id)
    {
        st.set(flags::INJURED_SEEN, rounds::injured(&summary));
        if summary.target_id != NO_ID && host::relation(id, summary.target_id) == relation::HOSTILE
        {
            st.target = summary.target_id;
            st.set(flags::AUTO_ATTACK, true);
        }
    }
    if side & combatant_flags::HOSTILE != 0 && rounds::spotted(id, side, others) {
        st.set(flags::SIGHTED, true);
    }
    st.store(id, None);
}

/// Runs one of the mod's inputs.
///
/// # Safety
/// The host calls it with the I/O buffer's addresses.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_on_action(
    input: *const u8,
    input_len: u32,
    output: *mut u8,
    output_len: u32,
) -> i32 {
    // SAFETY: these are the host's arguments.
    let Some(call) = (unsafe { mod_abi::action_call(input, input_len, output, output_len) }) else {
        return 0;
    };
    let ctx = *call.ctx();
    actions::run(&ctx, call.payload());
    call.finish()
}

#[cfg(target_arch = "wasm32")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
}
