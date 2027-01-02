//! Asks the hooks of mods for the prices in the stores that players have open
//! (`sim_core::prices`), in the stage of the mods' events, after the scripts opened a store.

use std::collections::{BTreeMap, BTreeSet};

use bevy_ecs::prelude::World;
use sim_core::SimId;
use sim_core::campaign::Campaign;
use sim_core::cold_cx::ColdCx;
use sim_core::prices::{
    LASTS_MS, MOST_PRICE, MOST_ROWS_OF_CALL, MOST_ROWS_OF_TICK, PriceAsk, PriceRow,
};

use super::mod_campaign::{CampaignBackend, Reader, Stores};
use super::scripts::Scripts;
use super::{Clock, Static, state};
use crate::hooks::Hooks;
use crate::inventory::price;
use crate::kv::WorldColdBackend;
use crate::script::quotes::{Quote, Quotes};
use crate::script::{Library, State};

/// A price that a store shows: who trades, whether they buy, and the item's template.
type Key = (u32, bool, String);

/// Everything that the players can buy and sell now, with the prices by the stores' terms.
fn on_sale(state: &State, library: &Library) -> BTreeMap<Key, (SimId, PriceRow)> {
    let mut rows: BTreeMap<Key, (SimId, PriceRow)> = BTreeMap::new();
    for (trader, trade) in &state.trades {
        let terms = trade.terms;
        let sides = [
            (terms.sells, true, trade.store, terms.markup),
            (terms.buys, false, state.pack_of(*trader), terms.markdown),
        ];
        for (is_open, is_buying, holder, percent) in sides {
            if !is_open {
                continue;
            }
            for (_, item) in state.items.held_by(holder) {
                if item.slot.is_some() || (item.plot && !is_buying) {
                    continue;
                }
                let Some(facts) = state.item_facts(library.items(), &item.template) else {
                    continue;
                };
                let template = crate::script::key(&facts.template);
                let row = rows.entry((*trader, is_buying, template.clone()));
                let (_, row) = row.or_insert_with(|| {
                    let cost = state.value(facts);
                    let row = PriceRow {
                        template,
                        cost,
                        count: 0,
                        price: u32::try_from(price(cost, percent)).unwrap_or(0),
                    };
                    (SimId(trade.store), row)
                });
                row.count = match item.infinite {
                    true => u32::MAX,
                    false => row.count.saturating_add(u32::from(item.stack.max(1))),
                };
            }
        }
    }
    rows
}

impl super::SimWorld {
    /// Lets the hooks of all mods change these prices, as for a store that a player has open. No
    /// store and no player gets them. `kjk mod check` tries the hooks with it.
    pub fn try_prices(&mut self, asked: PriceAsk, rows: Vec<PriceRow>) -> Vec<PriceRow> {
        let mut asked = [(asked, rows)];
        ask(&mut self.world, &mut asked);
        let [(_, rows)] = asked;
        rows
    }
}

/// The stage's part. It does nothing without a hook or without an open store.
pub(super) fn quote_prices(world: &mut World) {
    let scripts = world.resource::<Scripts>();
    if world.resource::<Hooks>().prices.is_empty()
        || (scripts.state.trades.is_empty() && scripts.state.quotes.is_empty())
    {
        return;
    }
    let level = world.resource::<Static>().0.clone();
    let Some(library) = level.scripts() else {
        return;
    };
    let now = world.resource::<Clock>().time_ms;
    let state = &scripts.state;
    let rows = on_sale(state, library);
    // Items without a price come first, then those whose price is the oldest.
    let quote_of = |(trader, is_buying, template): &Key| {
        let quotes = state.quotes.get(trader)?;
        quotes.0.get(&(*is_buying, template.clone())).copied()
    };
    let due = rows.keys().filter_map(|key| {
        let at_ms = quote_of(key).map(|quote| quote.at_ms);
        let is_due = at_ms.is_none_or(|at_ms| now >= at_ms.saturating_add(LASTS_MS));
        is_due.then_some((at_ms, key))
    });
    let mut due: Vec<(Option<u64>, &Key)> = due.collect();
    due.sort_unstable();
    due.truncate(MOST_ROWS_OF_TICK);
    let mut due: Vec<&Key> = due.into_iter().map(|(_, key)| key).collect();
    due.sort_unstable();
    let mut asked: Vec<(PriceAsk, Vec<PriceRow>)> = Vec::new();
    for key in due {
        let (store, row) = &rows[key];
        let ask = PriceAsk {
            store: *store,
            trader: SimId(key.0),
            is_buying: key.1,
        };
        match asked.last_mut() {
            Some((of, rows)) if *of == ask && rows.len() < MOST_ROWS_OF_CALL => {
                rows.push(row.clone());
            }
            _ => asked.push((ask, vec![row.clone()])),
        }
    }
    let known: BTreeSet<Key> = rows.into_keys().collect();
    if !asked.is_empty() {
        ask(world, &mut asked);
    }
    let mut scripts = world.resource_mut::<Scripts>();
    if note(&mut scripts.state, &known, asked, now) {
        scripts.gather_goods_again();
    }
}

/// Lets the hooks of all mods change the prices, one after the other. What a hook that fails did
/// to the prices of its call does not count.
fn ask(world: &mut World, asked: &mut [(PriceAsk, Vec<PriceRow>)]) {
    let moment = state::moment(world);
    let mut stores = Stores::taken_from(world);
    {
        let world = &*world;
        let reader = Reader::new(vec![world]);
        for (ask, rows) in asked {
            for source in &world.resource::<Hooks>().prices {
                let mut changed = rows.clone();
                let mut notices = Vec::new();
                let mut backend = CampaignBackend {
                    inner: WorldColdBackend {
                        kv: &mut stores.kv,
                        components: &mut stores.components,
                        events: &mut stores.events,
                        notices: &mut notices,
                    },
                    campaign: Some(&reader as &dyn Campaign),
                    requests: &mut stores.requests,
                    is_paused: false,
                    elsewhere: None,
                };
                let id = source.mod_id.as_str();
                let cx = ColdCx::new(id, source.mod_index, 0, true, &mut backend);
                let mut cx = cx.at(moment);
                if source.hook.quote(*ask, &mut changed, &mut cx).is_err() {
                    continue;
                }
                for (row, changed) in rows.iter_mut().zip(changed) {
                    row.price = changed.price.min(MOST_PRICE);
                }
            }
        }
    }
    stores.put_back(world);
}

/// Keeps the new prices and forgets those of items that are not on sale any more. It is true
/// when a price changed that a player sees.
fn note(
    state: &mut State,
    known: &BTreeSet<Key>,
    asked: Vec<(PriceAsk, Vec<PriceRow>)>,
    now: u64,
) -> bool {
    let mut has_changed = false;
    let trades = &state.trades;
    state.quotes.retain(|trader, quotes| {
        quotes.0.retain(|(is_buying, template), _| {
            let stays = known.contains(&(*trader, *is_buying, template.clone()));
            has_changed |= !stays;
            stays
        });
        trades.contains_key(trader)
    });
    // A trade has a list as soon as it is open, also an empty one. Without one the store's own
    // prices would count.
    for trader in state.trades.keys() {
        state.quotes.entry(*trader).or_insert_with(|| {
            has_changed = true;
            Quotes::default()
        });
    }
    for (ask, rows) in asked {
        let Some(quotes) = state.quotes.get_mut(&ask.trader.0) else {
            continue;
        };
        for row in rows {
            let quote = Quote {
                price: row.price,
                at_ms: now,
            };
            let was = quotes.0.insert((ask.is_buying, row.template), quote);
            has_changed |= was.is_none_or(|was| was.price != quote.price);
        }
    }
    has_changed
}
