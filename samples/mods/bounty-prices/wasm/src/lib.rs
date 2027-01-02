//! The service of Bounty Prices: what a bounty is worth.
//!
//! `kjk_on_event` counts the bounties that were claimed lately, and `kjk_service_call` answers
//! other mods with a price that falls with that number. The number is kept in the save. A
//! service can only read, so the answer never changes it.

#![no_std]

use mod_abi::interop::{Event, SCOPE_HOST, Value, method, question, store};
use mod_abi::wasm::{RPC_ERR_INVALID_BUFFER, RPC_ERR_UNKNOWN_METHOD};

mod_abi::export_io_buffer!();
mod_abi::export_service_buffer!();

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
}

/// The host calls it once when it loads the module. This module has nothing to prepare.
#[unsafe(no_mangle)]
pub extern "C" fn init_post_load() {}

/// The key under which the mod keeps the number of bounties that were claimed lately.
const CLAIMED: &str = "claimed";

/// How much each claimed bounty lowers the price, in percent.
const STEP: i64 = 5;

/// The most claimed bounties that lower the price. Then it is half of the usual reward.
const MOST_CLAIMED: i64 = 10;

fn claimed() -> Result<i64, i32> {
    let mut buffer = store::EMPTY;
    let kept = store::get(SCOPE_HOST, CLAIMED, &mut buffer)?;
    Ok(kept.and_then(Value::int).unwrap_or(0))
}

fn heard(event: &Event<'_>) -> Result<(), i32> {
    let change = match event.topic {
        "bounty.claimed" => 1,
        "module.entered" => -1,
        _ => return Ok(()),
    };
    let now = (claimed()? + change).clamp(0, MOST_CLAIMED);
    store::set(SCOPE_HOST, CLAIMED, Value::Int(now))
}

/// Hears `bounty.claimed` and `module.entered`.
///
/// # Safety
/// The host calls it with the event at `input`, which has `input_len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_on_event(input: *const u8, input_len: u32, _: *mut u8, _: u32) -> i32 {
    // SAFETY: the host wrote `input_len` bytes at `input`.
    let input = unsafe { core::slice::from_raw_parts(input, input_len as usize) };
    match Event::read(input).map(|event| heard(&event)) {
        Some(Ok(())) => 0,
        Some(Err(error)) => error,
        None => RPC_ERR_INVALID_BUFFER,
    }
}

/// The digits of `number`, written at the end of `text`.
fn digits(mut number: u64, text: &mut [u8; 20]) -> &[u8] {
    let mut from = text.len();
    loop {
        from -= 1;
        text[from] = b'0' + (number % 10) as u8;
        number /= 10;
        if number == 0 {
            return &text[from..];
        }
    }
}

/// Answers `price` with the price of a bounty whose usual reward is in the question.
///
/// # Safety
/// The host calls it with the question at `input` and room for the answer at `output`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_service_call(
    input: *const u8,
    input_len: u32,
    output: *mut u8,
    output_len: u32,
) -> i32 {
    // SAFETY: these are the arguments of the host.
    let question = unsafe { question(input, input_len, output, output_len) };
    if question.ctx.method_id != method("price") {
        return question.refuse(RPC_ERR_UNKNOWN_METHOD);
    }
    let usual = core::str::from_utf8(question.request).ok();
    let Some(usual) = usual.and_then(|text| text.parse::<u32>().ok()) else {
        return question.refuse(RPC_ERR_INVALID_BUFFER);
    };
    let claimed = match claimed() {
        Ok(claimed) => claimed.clamp(0, MOST_CLAIMED),
        Err(error) => return question.refuse(error),
    };
    let price = u64::from(usual) * (100 - STEP * claimed) as u64 / 100;
    question.answer(digits(price, &mut [0; 20]))
}
