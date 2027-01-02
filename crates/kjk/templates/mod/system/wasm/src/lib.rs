//! Three shops earn credits for the party.
//!
//! - `kjk_system_tick` runs once a second and lets each shop earn for one second.
//! - `kjk_on_time_advance` does the same for the time that was skipped.
//! - `kjk_on_event` pays the party when it enters an area.

#![no_std]

use mod_abi::campaign::{CREDITS, Good, Leg, Owner, economy, table, work};
use mod_abi::interop::{Event, fact, method};
use mod_abi::wasm::RPC_ERR_INVALID_BUFFER;

mod_abi::export_io_buffer!();

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
}

/// The game calls it once when it loads the module. This module has nothing to prepare.
#[unsafe(no_mangle)]
pub extern "C" fn init_post_load() {}

/// The table `[tables.shops]` of `mod.toml`.
const SHOPS: u32 = method("shops");
/// The shops, and how many credits each one earns in an hour.
const EARN: [(&str, u64); 3] = [("apartments", 60), ("cantina", 180), ("garage", 120)];
/// The most credits that wait in one shop.
const MOST: u64 = 1_000;
/// The table counts in parts of a credit, because a shop earns less than one in a second.
const PARTS: u64 = 3_600;

/// What a shop has earned, in parts of a credit.
fn earned(shop: &str) -> Result<u64, i32> {
    let mut row = [0; 8];
    let found = table::get(SHOPS, shop.as_bytes(), &mut row)?;
    Ok(found.map_or(0, |_| u64::from_le_bytes(row)))
}

fn keep(shop: &str, parts: u64) -> Result<(), i32> {
    table::set(SHOPS, shop.as_bytes(), &parts.to_le_bytes())
}

/// Lets all shops earn for some seconds.
fn earn(seconds: u32) -> Result<(), i32> {
    for (shop, credits) in EARN {
        let parts = earned(shop)? + credits * u64::from(seconds);
        keep(shop, parts.min(MOST * PARTS))?;
    }
    Ok(())
}

/// Takes the whole credits out of all shops and asks the game to give them to the party. The
/// number of the trade is the amount, so that an answer names it again.
fn pay(player: u32) -> Result<(), i32> {
    let mut amount = 0;
    for (shop, _) in EARN {
        let parts = earned(shop)?;
        amount += (parts / PARTS) as u32;
        keep(shop, parts % PARTS)?;
    }
    if amount == 0 {
        return Ok(());
    }
    let good = Good::Money {
        currency: CREDITS,
        amount,
    };
    // A part without `from` makes something new.
    let part = Leg {
        from: None,
        to: Some(Owner::PARTY),
        good,
    };
    economy::trade(amount, player, &[part])
}

/// The game refused to pay, so the credits go back into the first shop.
fn put_back(event: &Event<'_>) -> Result<(), i32> {
    let amount = fact(event.payload, "number").and_then(|number| number.parse::<u64>().ok());
    let (shop, _) = EARN[0];
    keep(shop, earned(shop)? + amount.unwrap_or(0) * PARTS)
}

/// Runs once a second.
///
/// # Safety
/// The game calls it with its input and with room for the output.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_system_tick(input: *const u8, _: u32, output: *mut u8, _: u32) -> i32 {
    // SAFETY: these are the arguments of the game.
    let work = unsafe { work(input, output) };
    match earn(1) {
        Ok(()) => work.done(),
        Err(error) => error,
    }
}

/// Runs after time was skipped, for example because the party rested.
///
/// # Safety
/// The game calls it with its input and with room for the output.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_on_time_advance(
    input: *const u8,
    _: u32,
    output: *mut u8,
    _: u32,
) -> i32 {
    // SAFETY: these are the arguments of the game.
    let work = unsafe { work(input, output) };
    match earn(work.ctx.skipped_s) {
        Ok(()) => work.done(),
        Err(error) => error,
    }
}

/// Hears the events of `[events.subscribe]`.
///
/// # Safety
/// The game calls it with an event at `input`, which has `input_len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_on_event(input: *const u8, input_len: u32, _: *mut u8, _: u32) -> i32 {
    // SAFETY: the game wrote `input_len` bytes at `input`.
    let input = unsafe { core::slice::from_raw_parts(input, input_len as usize) };
    let Some(event) = Event::read(input) else {
        return RPC_ERR_INVALID_BUFFER;
    };
    let done = match (event.topic, event.actors()) {
        ("module.entered", [Some(player), _]) => pay(player),
        ("trade.refused", _) => put_back(&event),
        _ => Ok(()),
    };
    done.map_or_else(|error| error, |()| 0)
}
