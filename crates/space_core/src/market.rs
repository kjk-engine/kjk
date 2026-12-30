//! Prices that follow the stock, and traders who look for the best way.
//!
//! A full market sells cheaply, and an empty one pays well. Traders therefore carry goods
//! from where they are made to where they are used up, and each trip makes the difference
//! a little smaller. Every trader misjudges what each way brings, by at most the part
//! `misjudged` of it, so that not all of them choose the same one.

use sim_core::{InternId, SimRng};
use space_api::{Deal, EconomyModel, Shelf, Trader};
use vehicle_api::ModelKey;

const KEYS: [ModelKey; 3] = [
    ModelKey::with(
        "spread",
        0.5,
        [0.0, 1.0],
        "How much cheaper than usual a full market is, and how much dearer an empty one. With 0.5 a full market asks half of the usual price, and an empty one half as much again.",
    ),
    ModelKey::with(
        "least_gain",
        0.05,
        [0.0, 10.0],
        "A trader carries goods only when they bring in more than this share of what they cost.",
    ),
    ModelKey::with(
        "misjudged",
        0.25,
        [0.0, 1.0],
        "How far a trader misjudges what a way brings in, as a share of it.",
    ),
];

/// The usual economy of kjk. The records of the kind `economy` name it `market`.
pub struct Market;

impl Market {
    fn price(numbers: &[f32], shelf: &Shelf, stock: f64) -> f64 {
        let fill = stock / shelf.most;
        let fill = if fill < 0.0 { 0.0 } else { fill };
        let fill = if fill > 1.0 { 1.0 } else { fill };
        f64::from(shelf.price) * (1.0 + f64::from(numbers[0]) * (1.0 - 2.0 * fill))
    }

    /// How many units there is room for.
    fn room(shelf: &Shelf) -> f64 {
        (shelf.most - shelf.stock).floor()
    }
}

fn least(a: f64, b: f64) -> f64 {
    if b < a { b } else { a }
}

/// The best way so far.
struct Best {
    /// What it brings in for each second.
    rate: f64,
    deal: Deal,
}

fn better(best: &mut Option<Best>, rate: f64, deal: Deal) {
    if best.as_ref().is_none_or(|best| rate > best.rate) {
        *best = Some(Best { rate, deal });
    }
}

impl EconomyModel for Market {
    fn id(&self) -> &'static str {
        "market"
    }

    fn keys(&self) -> &'static [ModelKey] {
        &KEYS
    }

    fn price(&self, numbers: &[f32], shelf: &Shelf) -> f64 {
        Self::price(numbers, shelf, shelf.stock)
    }

    fn next(&self, numbers: &[f32], trader: &Trader<'_>, rng: &mut SimRng) -> Option<Deal> {
        let (least_gain, misjudged) = (f64::from(numbers[1]), numbers[2]);
        let mut best = None;
        for offer in trader.others {
            let judged = f64::from(1.0 + rng.range(-misjudged, misjudged));
            let seconds = offer.way_s + trader.stay_s;
            let mut weigh = |good: InternId, units: f64, cost: f64| {
                let Some(there) = offer.shelf(good) else {
                    return;
                };
                let units = least(units, Self::room(there));
                if units < 1.0 {
                    return;
                }
                let pays = Self::price(numbers, there, there.stock + units / 2.0);
                let gain = units * (pays - cost);
                if gain <= units * cost * least_gain {
                    return;
                }
                let deal = Deal {
                    buys: trader.cargo.is_none().then_some((good, units as u32)),
                    to: offer.at,
                };
                better(&mut best, gain * judged / seconds, deal);
            };
            if let Some((good, units)) = trader.cargo {
                // It is paid for already, so every price is a good one.
                weigh(good, f64::from(units), 0.0);
                continue;
            }
            for here in trader.here {
                let units = least(f64::from(trader.hold), here.stock.floor());
                let cost = Self::price(numbers, here, here.stock - units / 2.0);
                let units = match cost > 0.0 {
                    true => least(units, (trader.credits as f64 / cost).floor()),
                    false => units,
                };
                weigh(here.good, units, cost);
            }
        }
        if let Some(best) = best {
            return Some(best.deal);
        }
        // Nothing here is worth the way. The trader looks somewhere else.
        let others = u32::try_from(trader.others.len()).ok()?;
        let to = trader.others.get(rng.below(others.max(1)) as usize)?.at;
        Some(Deal { buys: None, to })
    }
}
