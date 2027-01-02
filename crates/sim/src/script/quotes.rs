//! The prices that mods made for the stores that players have open (`sim_core::prices`). They
//! belong to the area, like the trades. A game without such a mod has none.

use std::collections::BTreeMap;

use super::State;
use crate::wire::{DecodeError, Reader, Writer};

/// A price that the player sees and pays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Quote {
    pub price: u32,
    /// The simulation time at which the mods named it.
    pub at_ms: u64,
}

/// The prices of one open trade: whether the player buys the item, and its template.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Quotes(pub BTreeMap<(bool, String), Quote>);

impl Quotes {
    pub fn price(&self, is_buying: bool, template: &str) -> Option<u32> {
        let quote = self.0.get(&(is_buying, super::key(template)))?;
        Some(quote.price)
    }
}

/// What a player sees of [`Quotes`] (`inventory::Goods::offers`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    /// The character who trades.
    pub trader: u32,
    pub is_buying: bool,
    pub template: String,
    pub price: u32,
}

impl Offer {
    pub(crate) fn encode(&self, out: &mut Writer) {
        out.u32(self.trader);
        out.u8(u8::from(self.is_buying));
        out.string(&self.template);
        out.u32(self.price);
    }

    pub(crate) fn decode(input: &mut Reader) -> Result<Self, DecodeError> {
        Ok(Self {
            trader: input.u32()?,
            is_buying: input.u8()? != 0,
            template: input.string()?,
            price: input.u32()?,
        })
    }
}

impl State {
    /// The price of an item in the trade of `trader`. `usual` is the price by the store's own
    /// terms. `None` means that the mods have not named a price yet, and then nobody can buy
    /// or sell it.
    pub(crate) fn price_in_trade(
        &self,
        trader: u32,
        is_buying: bool,
        template: &str,
        usual: i32,
    ) -> Option<i32> {
        let Some(quotes) = self.quotes.get(&trader) else {
            return Some(usual);
        };
        let price = quotes.price(is_buying, template)?;
        Some(i32::try_from(price).unwrap_or(i32::MAX))
    }

    /// The prices as the players see them.
    pub(super) fn offers(&self) -> Vec<Offer> {
        let quotes = self.quotes.iter();
        quotes
            .flat_map(|(trader, quotes)| {
                (quotes.0.iter()).map(|((is_buying, template), quote)| Offer {
                    trader: *trader,
                    is_buying: *is_buying,
                    template: template.clone(),
                    price: quote.price,
                })
            })
            .collect()
    }
}

pub(super) fn encode(quotes: &BTreeMap<u32, Quotes>, out: &mut Writer) {
    out.u32(quotes.len() as u32);
    for (trader, quotes) in quotes {
        out.u32(*trader);
        out.u32(quotes.0.len() as u32);
        for ((is_buying, template), quote) in &quotes.0 {
            out.u8(u8::from(*is_buying));
            out.string(template);
            out.u32(quote.price);
            out.u64(quote.at_ms);
        }
    }
}

pub(super) fn decode(input: &mut Reader) -> Result<BTreeMap<u32, Quotes>, DecodeError> {
    let mut all = BTreeMap::new();
    for _ in 0..input.u32()? {
        let trader = input.u32()?;
        let mut quotes = Quotes::default();
        for _ in 0..input.u32()? {
            let of = (input.u8()? != 0, input.string()?);
            let (price, at_ms) = (input.u32()?, input.u64()?);
            quotes.0.insert(of, Quote { price, at_ms });
        }
        all.insert(trader, quotes);
    }
    Ok(all)
}
