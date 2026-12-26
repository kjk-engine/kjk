//! The takedowns.
//!
//! `kjk_on_action` runs when a player presses one of the two keys. It looks for an enemy who is
//! close, has not noticed the character and looks the other way. Then it asks the host for a move
//! that both characters do together, and it gives the attacker the component `takedown`.
//!
//! `kjk_actor_tick` runs in every tick for characters with that component. After 1.1 seconds it
//! decides what happens to the target. When the move is over, or when somebody breaks it, the
//! function removes the component and does not run any more.
//!
//! Both functions run only on the host. They work in real-time combat and in Classic combat.

#![no_std]

use mod_abi::faction::Regard;
use mod_abi::faction::faction;
use mod_abi::interact::interact::{self, Move};
use mod_abi::interact::{PairFacing, Noise, StateRow, actor_state, actors, hold_flags};
use mod_abi::interop::store;
use mod_abi::wasm::host::sin_cos_deg;
use mod_abi::{read_u32_le, read_u64_le};

mod_abi::export_io_buffer!();

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
}

/// The host calls it once when it loads the module. This module has nothing to prepare.
#[unsafe(no_mangle)]
pub extern "C" fn init_post_load() {}

/// The only component of the mod, `[components.takedown]`.
const TAKEDOWN: u32 = 0;
/// `[inputs.choke]` and `[inputs.assassinate]`.
const CHOKE: u16 = 1;
const ASSASSINATE: u16 = 2;

/// How close the target has to be, in metres.
const REACH_M: f32 = 2.0;
/// The character has to be in the half circle behind the target. This is the cosine of the angle
/// between where the target looks and where the character is. -0.35 is an angle of 110 degrees.
const BEHIND: f32 = -0.35;
/// How far behind the target the character stands during the move, in metres.
const DISTANCE_M: f32 = 0.6;
/// How long the move is, and when the target falls, in milliseconds.
const LASTS_MS: u32 = 1_400;
const FALLS_AFTER_MS: u64 = 1_100;
/// The host begins the move at the end of the tick in which the player pressed the key. The
/// character is not held before that.
const BEGINS_WITHIN_MS: u64 = 50;
/// How long the target stays unconscious after a choke hold, in milliseconds.
const SLEEPS_MS: u32 = 60_000;
/// The animations of the attacker and of the target, from `records/moves.rec.toml`.
const NECK_HOLD: &str = "stealth-takedown:anim/neck_hold";
const HELD_BY_NECK: &str = "stealth-takedown:anim/held_by_neck";
/// How far away the other enemies hear a choke hold and a kill, in metres.
const CHOKE_NOISE_M: f32 = 2.0;
const KILL_NOISE_M: f32 = 5.0;

/// What a function of the module gives back when its input makes no sense.
const REFUSED: i32 = -100;

/// The component of a character that does a takedown.
#[derive(Clone, Copy)]
struct Takedown {
    target: u32,
    /// [`CHOKE`] or [`ASSASSINATE`]. It is 0 when the target has fallen already.
    kind: u32,
    since_ms: u64,
}

impl Takedown {
    fn to_bytes(self) -> [u8; 16] {
        let mut out = [0; 16];
        out[..4].copy_from_slice(&self.target.to_le_bytes());
        out[4..8].copy_from_slice(&self.kind.to_le_bytes());
        out[8..].copy_from_slice(&self.since_ms.to_le_bytes());
        out
    }

    fn of(who: u32) -> Result<Option<Self>, i32> {
        let mut row = [0; 16];
        if store::component(TAKEDOWN, who, &mut row)?.is_none() {
            return Ok(None);
        }
        let facts = (
            read_u32_le(&row, 0),
            read_u32_le(&row, 4),
            read_u64_le(&row, 8),
        );
        let (Some(target), Some(kind), Some(since_ms)) = facts else {
            return Err(REFUSED);
        };
        Ok(Some(Self {
            target,
            kind,
            since_ms,
        }))
    }
}

/// Whether `own` is behind `other`.
fn is_behind(own: &StateRow, other: &StateRow) -> bool {
    let (sin, cos) = sin_cos_deg(other.yaw_deg);
    let way = [own.at_m[0] - other.at_m[0], own.at_m[1] - other.at_m[1]];
    let along = way[0] * cos + way[1] * sin;
    let square = way[0] * way[0] + way[1] * way[1];
    // The same as `along / length < BEHIND`, without a square root.
    along < 0.0 && along * along > BEHIND * BEHIND * square
}

/// Whether the character `who` can surprise `target`.
fn can_surprise(who: u32, own: &StateRow, target: u32) -> Result<bool, i32> {
    let Some(other) = interact::state_of(target)? else {
        return Ok(false);
    };
    let is_free = other.is(actor_state::ALIVE) && !other.is(actor_state::HELD);
    // The story needs some characters. A choke hold needs a human body that breathes.
    let unfit = actor_state::PROTECTED | actor_state::DROID | actor_state::BEAST;
    Ok(is_free
        && other.state & unfit == 0
        && is_behind(own, &other)
        && faction::regard(target, who)? == Some(Regard::Enemy)
        && !interact::has_noticed(target, who)?)
}

/// The character `who` begins a takedown, if somebody is there.
fn begin(who: u32, kind: u16, now_ms: u64) -> Result<(), i32> {
    let Some(own) = interact::state_of(who)? else {
        return Ok(());
    };
    if !own.is(actor_state::ALIVE | actor_state::STEALTH) || own.is(actor_state::HELD) {
        return Ok(());
    }
    // The nearest character comes first.
    for &target in interact::near(who, REACH_M, &mut [0; 16])? {
        if !can_surprise(who, &own, target)? {
            continue;
        }
        let row = Takedown {
            target,
            kind: u32::from(kind),
            since_ms: now_ms,
        };
        store::set_component(TAKEDOWN, who, &row.to_bytes())?;
        // The host checks once more that the two see each other and that there is room.
        return interact::begin(&Move {
            actor: who,
            target,
            offset_m: [-DISTANCE_M, 0.0, 0.0],
            facing: PairFacing::SameWay,
            duration_ms: LASTS_MS,
            animations: [NECK_HOLD, HELD_BY_NECK],
            flags: hold_flags::LOCK_MOVE
                | hold_flags::LOCK_TURN
                | hold_flags::BREAK_ON_DAMAGE
                | hold_flags::SILENT,
        });
    }
    Ok(())
}

/// What happens to the target.
fn finish(who: u32, takedown: Takedown) -> Result<(), i32> {
    let target = takedown.target;
    let radius_m = if takedown.kind == u32::from(CHOKE) {
        interact::set_unconscious(target, SLEEPS_MS, true)?;
        CHOKE_NOISE_M
    } else {
        // The blow takes everything that the target has.
        let left = interact::state_of(target)?.map_or(0, |state| state.vitality);
        interact::deal_blow(who, target, left.unsigned_abs(), true)?;
        KILL_NOISE_M
    };
    let at_m = interact::state_of(who)?.unwrap_or_default().at_m;
    interact::make_noise(Noise {
        at_m,
        radius_m,
        source: who,
    })?;
    let done = Takedown {
        kind: 0,
        ..takedown
    };
    store::set_component(TAKEDOWN, who, &done.to_bytes())
}

/// The work of one tick for a character that does a takedown.
fn work(who: u32, now_ms: u64) -> Result<(), i32> {
    let Some(takedown) = Takedown::of(who)? else {
        return Ok(());
    };
    let past_ms = now_ms.saturating_sub(takedown.since_ms);
    let hold = interact::hold_of(who)?;
    let is_on = hold.is_some_and(|hold| hold.is_mine == 1 && hold.partner == takedown.target);
    if !is_on {
        if past_ms < BEGINS_WITHIN_MS {
            return Ok(());
        }
        // The move is over, or somebody broke it, or it did not begin.
        store::remove_component(TAKEDOWN, who)?;
        return Ok(());
    }
    if takedown.kind != 0 && past_ms >= FALLS_AFTER_MS {
        finish(who, takedown)?;
    }
    Ok(())
}

/// # Safety
/// The host calls it with its input and a place for the output.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_on_action(
    input: *const u8,
    input_len: u32,
    output: *mut u8,
    output_len: u32,
) -> i32 {
    // SAFETY: these are the arguments of the host.
    let Some(call) = (unsafe { mod_abi::action_call(input, input_len, output, output_len) }) else {
        return REFUSED;
    };
    let ctx = call.ctx();
    if matches!(ctx.tag, CHOKE | ASSASSINATE)
        && let Err(error) = begin(ctx.actor, ctx.tag, ctx.now_ms)
    {
        return error;
    }
    call.finish()
}

/// # Safety
/// The host calls it with its input.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_actor_tick(input: *const u8, _: u32, _: *mut u8, _: u32) -> i32 {
    // SAFETY: this is the argument of the host.
    let actors = unsafe { actors(input) };
    for row in actors.rows {
        if let Err(error) = work(row.who, actors.ctx.now_ms) {
            return error;
        }
    }
    0
}
