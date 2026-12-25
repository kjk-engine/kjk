//! The prices of stores as mods change them (`kjk_price_quote`).
//!
//! The host asks the hooks for prices as soon as a player opens a store, again when the store
//! or the player has something new, and once a second. The player pays the price that the store
//! shows. The hooks work one after the other in the load order of the mods, and each one
//! receives the prices that the one before it left.

use std::sync::Arc;

pub use mod_abi::campaign::MOST_PRICES as MOST_ROWS_OF_CALL;

use crate::SimId;
use crate::cold_cx::ColdCx;

/// The most prices that a world asks for in one tick. The rest come in the next ticks.
pub const MOST_ROWS_OF_TICK: usize = 256;
/// How long a price counts before the host asks again.
pub const LASTS_MS: u64 = 1_000;
/// The highest price.
pub const MOST_PRICE: u32 = i32::MAX as u32;

/// Which store asks for prices, and for whom.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PriceAsk {
    pub store: SimId,
    /// The character who trades.
    pub trader: SimId,
    /// The trader buys from the store. Otherwise the trader sells to it.
    pub is_buying: bool,
}

/// The price of one kind of item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PriceRow {
    /// The name of the item's template, in lower case letters.
    pub template: String,
    /// What the item is worth by the game's data, before the store's markup.
    pub cost: u32,
    /// How many of it the seller has. A store that never runs out of it has `u32::MAX`.
    pub count: u32,
    /// What the trader pays or gets for one. The hook changes it.
    pub price: u32,
}

/// A mod's hook. It can read the campaign and the mod's own values, and it can change only the
/// prices.
pub trait PriceHook: Send + Sync {
    fn quote(&self, ask: PriceAsk, rows: &mut [PriceRow], cx: &mut ColdCx) -> Result<(), String>;
}

/// A hook with the mod that it belongs to.
#[derive(Clone)]
pub struct PriceSource {
    pub mod_index: u32,
    pub mod_id: String,
    pub hook: Arc<dyn PriceHook>,
}

impl std::fmt::Debug for PriceSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PriceSource")
            .field("mod_index", &self.mod_index)
            .field("mod_id", &self.mod_id)
            .finish_non_exhaustive()
    }
}
