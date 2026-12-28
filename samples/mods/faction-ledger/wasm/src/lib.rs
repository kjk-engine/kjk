//! The prices of Faction Ledger. A merchant sells to the member of a guild for less.
//!
//! The rest of the mod is the script `scripts/ledger.rhai`. A script cannot change prices, so this
//! small module does it. It asks the game for the rank of the player who buys something. It keeps
//! nothing itself.

#![no_std]

use mod_abi::campaign::{name_number, prices};
use mod_abi::faction::faction;

mod_abi::export_io_buffer!();

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
}

/// The host calls it once when it loads the module. This module has nothing to prepare.
#[unsafe(no_mangle)]
pub extern "C" fn init_post_load() {}

/// The guilds of `records/guilds.rec.toml`.
const GUILDS: [u64; 3] = [
    name_number("faction-ledger:faction/dock_guild"),
    name_number("faction-ledger:faction/smugglers"),
    name_number("faction-ledger:faction/salvagers"),
];

/// How much less a member pays for each rank, in percent. The lowest rank counts as the first.
const PERCENT_OF_RANK: u32 = 5;
/// The most that a member saves, in percent.
const MOST_PERCENT: u32 = 50;

/// How much less this character pays, in percent. The guild with the highest rank counts.
fn discount(who: u32) -> Result<u32, i32> {
    let mut best = 0;
    for guild in GUILDS {
        if let Some(rank) = faction::rank(who, guild)? {
            let ranks = rank.max(0) as u32 + 1;
            best = best.max(ranks.saturating_mul(PERCENT_OF_RANK));
        }
    }
    Ok(best.min(MOST_PERCENT))
}

/// Changes the prices that a merchant asks for. What a merchant pays stays as it is.
///
/// # Safety
/// The host calls it with the prices and with room for the new ones.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_price_quote(input: *const u8, _: u32, output: *mut u8, _: u32) -> i32 {
    // SAFETY: these are the arguments of the host.
    let prices = unsafe { prices(input, output) };
    let percent = match prices.ctx.is_buying {
        0 => Ok(0),
        _ => discount(prices.ctx.trader),
    };
    match percent {
        Ok(percent) => prices.answer(|row| {
            let price = u64::from(row.price) * u64::from(100 - percent) / 100;
            // Something that costs money never becomes free.
            (price as u32).max(row.price.min(1))
        }),
        Err(error) => error,
    }
}
