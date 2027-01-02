//! A guest that uses every function of `kjk.interact@1`, for the checks of the session layer
//! (`session::interact_probes`).
//!
//! `kjk_on_event` hears `test.first` to `test.fifth`. Each reads what the changes of the one
//! before did, counts the answers that are right, keeps their number under the name of the test
//! and asks for the next changes. The two actors of the event are players. The guest also
//! counts the events about characters, and the reasons why a change was refused.
//!
//! `kjk_actor_tick` counts its calls for the character that has the component of the guest, and
//! how often a move held that character.

#![no_std]

// The guests' panic handler.
use kit as _;

use mod_abi::interact::interact::{self, Move};
use mod_abi::interact::{PairFacing, HoldRow, Noise, actor_state, actors, hold_flags};
use mod_abi::interop::{Event, SCOPE_HOST, Value, fact, store};

mod_abi::export_io_buffer!();

#[unsafe(no_mangle)]
pub extern "C" fn init_post_load() {}

/// The only component of the guest, `[components.mark]`.
const MARK: u32 = 0;
/// A number that no character has.
const NOBODY: u32 = 999_999;
const FLAGS: u16 = hold_flags::LOCK_MOVE | hold_flags::LOCK_TURN | hold_flags::INVULNERABLE;

/// Counts the answers that are right. The number of the first wrong one is kept as `wrong`.
#[derive(Default)]
struct Count {
    all: i64,
    good: i64,
}

impl Count {
    fn check(&mut self, is_good: bool) -> Result<(), i32> {
        self.all += 1;
        if is_good {
            self.good += 1;
            return Ok(());
        }
        store::set(SCOPE_HOST, "wrong", Value::Int(self.all))
    }
}

fn add(key: &str) -> Result<(), i32> {
    let mut buffer = store::EMPTY;
    let before = store::get(SCOPE_HOST, key, &mut buffer)?;
    let before = before.and_then(Value::int).unwrap_or(0);
    store::set(SCOPE_HOST, key, Value::Int(before + 1))
}

/// The move that the first character does with the second one.
fn paired(actor: u32, target: u32) -> Move<'static> {
    Move {
        actor,
        target,
        offset_m: [-0.9, 0.0, 0.0],
        facing: PairFacing::SameWay,
        duration_ms: 400,
        animations: ["ja:BOTH_KYLE_PA_1", "ja:BOTH_PLAYER_PA_1"],
        flags: FLAGS,
    }
}

fn first(count: &mut Count, a: u32, b: u32) -> Result<(), i32> {
    count.check(interact::hold_of(a)?.is_none())?;
    count.check(interact::hold_of(NOBODY)?.is_none())?;
    count.check(interact::state_of(NOBODY)?.is_none())?;
    let one = interact::state_of(a)?.unwrap_or_default();
    count.check(one.is(actor_state::ALIVE) && one.vitality == one.most_vitality)?;
    let other = interact::state_of(b)?.unwrap_or_default();
    let is_near = square(one.at_m, other.at_m) < 9.0;
    count.check(is_near && one.at_m != other.at_m && one.vitality > 1)?;
    count.check(interact::near(a, 3.0, &mut [0; 4])? == [b])?;
    count.check(interact::near(a, 0.1, &mut [0; 4])?.is_empty())?;
    count.check(interact::has_noticed(a, b)? && !interact::has_noticed(a, NOBODY)?)?;
    store::set_component(MARK, a, &[1, 0, 0, 0])?;

    // These are refused: an animation that does not exist, a move of one character with itself,
    // a character that is awake, stealth without a stealth unit, and a blow against a friend.
    let unknown = Move {
        animations: ["ja:BOTH_NOTHING", ""],
        ..paired(a, b)
    };
    interact::begin(&unknown)?;
    interact::begin(&paired(a, a))?;
    interact::wake(a)?;
    interact::set_stealth(b, true, false)?;
    interact::deal_blow(a, b, 1, true)?;
    interact::begin(&paired(a, b))
}

/// How far two places are from each other, multiplied by itself.
fn square(a: [f32; 3], b: [f32; 3]) -> f32 {
    let way = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    way[0] * way[0] + way[1] * way[1] + way[2] * way[2]
}

/// Whether a move of the guest with `partner` still holds a character for some time.
fn is_held_with(hold: Option<HoldRow>, partner: u32) -> bool {
    hold.is_some_and(|hold| {
        hold.partner == partner
            && (300..400).contains(&hold.hold_left_ms)
            && (hold.faint_left_ms, hold.flags, hold.is_mine) == (0, FLAGS, 1)
    })
}

fn second(count: &mut Count, a: u32, b: u32) -> Result<(), i32> {
    count.check(is_held_with(interact::hold_of(a)?, b))?;
    count.check(is_held_with(interact::hold_of(b)?, a))?;
    let [one, other] = [a, b].map(|who| interact::state_of(who).ok().flatten());
    let (one, other) = (one.unwrap_or_default(), other.unwrap_or_default());
    let turned = one.yaw_deg - other.yaw_deg;
    count.check(one.is(actor_state::HELD) && (-1.0..1.0).contains(&turned))?;
    interact::cancel(b)?;
    interact::set_stealth(a, true, true)?;
    interact::make_noise(Noise {
        source: a,
        at_m: [0.0; 3],
        radius_m: 5.0,
    })
}

fn third(count: &mut Count, a: u32, b: u32) -> Result<(), i32> {
    count.check(interact::hold_of(a)?.is_none())?;
    count.check(interact::hold_of(b)?.is_none())?;
    interact::set_stealth(a, false, false)?;
    interact::set_unconscious(b, 5_000, true)
}

fn fourth(count: &mut Count, a: u32, b: u32) -> Result<(), i32> {
    let hold = interact::hold_of(b)?;
    count.check(hold.is_some_and(|hold| {
        hold.partner == u32::MAX
            && hold.hold_left_ms == 0
            && (4_900..5_000).contains(&hold.faint_left_ms)
            && (hold.flags, hold.is_mine) == (0, 0)
    }))?;
    let state = interact::state_of(b)?.unwrap_or_default().state;
    count.check(state == actor_state::UNCONSCIOUS)?;
    store::remove_component(MARK, a)?;
    interact::wake(b)
}

fn fifth(count: &mut Count, b: u32) -> Result<(), i32> {
    count.check(interact::hold_of(b)?.is_none())
}

fn heard(event: &Event<'_>) -> Result<(), i32> {
    let mut count = Count::default();
    let [a, b] = event.actors().map(|actor| actor.unwrap_or(NOBODY));
    match event.topic {
        "test.first" => first(&mut count, a, b)?,
        "test.second" => second(&mut count, a, b)?,
        "test.third" => third(&mut count, a, b)?,
        "test.fourth" => fourth(&mut count, a, b)?,
        "test.fifth" => fifth(&mut count, b)?,
        "change.refused" => return add(fact(event.payload, "reason").unwrap_or("none")),
        topic => return add(topic),
    }
    store::set(SCOPE_HOST, event.topic, Value::Int(count.good))
}

/// # Safety
/// The host calls it with the event at `input`, which has `input_len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_on_event(input: *const u8, input_len: u32, _: *mut u8, _: u32) -> i32 {
    // SAFETY: the host wrote `input_len` bytes at `input`.
    let input = unsafe { core::slice::from_raw_parts(input, input_len as usize) };
    match Event::read(input).map(|event| heard(&event)) {
        Some(Ok(())) => 0,
        Some(Err(error)) => error,
        None => -100,
    }
}

/// # Safety
/// The host calls it with its input.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_actor_tick(input: *const u8, _: u32, _: *mut u8, _: u32) -> i32 {
    // SAFETY: this is the argument of the host.
    let actors = unsafe { actors(input) };
    for row in actors.rows {
        let is_held = row.state & actor_state::HELD != 0;
        let counted = add("ticks").and_then(|()| if is_held { add("held ticks") } else { Ok(()) });
        if let Err(error) = counted {
            return error;
        }
    }
    0
}
