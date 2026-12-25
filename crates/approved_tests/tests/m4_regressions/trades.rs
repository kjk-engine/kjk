//! What the party has is taken once, also when players in several cells reach
//! for it in the same tick. The cell with the higher number then does the tick
//! again with what is left.

use std::collections::BTreeMap;

use script_ncs::vm::ObjectId;
use sim::action::{Action, Workbench};
use sim::inventory::workshop::{self, Recipe, Workshop};
use sim::inventory::{Catalog, FIRST_ITEM, ItemFacts, Items, PARTY, Terms, Trade};
use sim::notice::Notice;
use sim::rng::SimRng;
use sim::script::{MODULE, global};
use sim::{CampaignIntent, CellId, Command, Seat, SnapshotHash, StepReason, TickInput, Universe};

use crate::{A, B, C, avatar, commoner, item, move_over, run_script, scripted, step, universe};

/// An item that stacks, and one that does not. Each is worth one credit in a
/// store and one component at a workbench.
const PART: &str = "part";
const GEM: &str = "gem";

/// The store of the player in cell 0. Each other cell's store has the next id.
const STORE: u32 = 900_000;

/// A trade with `store`, which buys and sells at the worth of an item.
pub(crate) fn trade(store: u32) -> Trade {
    let terms = Terms {
        markup: 100,
        markdown: 100,
        sells: true,
        buys: true,
    };
    Trade { store, terms }
}

/// What a player does with one item.
#[derive(Debug, Clone, Copy)]
enum Deal {
    Buy(u32),
    Sell(u32),
    /// Makes a [`PART`] out of one component.
    Make,
    /// Breaks an item down into one component.
    Break(u32),
}

impl Deal {
    /// A random deal among those that `trader` could do with `items`.
    fn pick(rng: &mut SimRng, trader: &Trader, items: &Items) -> Option<Deal> {
        let mut from = |holder: u32| {
            let held: Vec<u32> = items.held_ids(holder).collect();
            let at = rng.below(held.len().max(1) as u32) as usize;
            held.get(at).copied()
        };
        let (offered, owned) = (from(trader.store), from(PARTY));
        match rng.below(5) {
            0 => offered.map(Deal::Buy),
            1 => owned.map(Deal::Sell),
            2 => owned.map(Deal::Break),
            3 => Some(Deal::Make),
            _ => None,
        }
    }
}

/// A player at the store and the workbench of a cell.
#[derive(Debug)]
struct Trader {
    cell: CellId,
    seat: Seat,
    body: u32,
    store: u32,
}

impl Trader {
    fn action(&self, deal: Deal) -> Action {
        let store = self.store;
        let bench = Workbench {
            list: String::new(),
            lab: false,
            maker: self.body,
        };
        match deal {
            Deal::Buy(item) => Action::Buy { store, item },
            Deal::Sell(item) => Action::Sell { store, item },
            Deal::Make => Action::Create { bench, row: 0 },
            Deal::Break(item) => Action::Breakdown { bench, item },
        }
    }
}

/// The credits, the components, and how many items of each template every
/// holder has.
#[derive(Debug, Clone, PartialEq)]
struct Ledger {
    gold: i32,
    components: i32,
    goods: BTreeMap<(u32, String), i32>,
}

impl Ledger {
    fn of(gold: i32, components: i32, items: &Items) -> Self {
        let mut ledger = Self {
            gold,
            components,
            goods: BTreeMap::new(),
        };
        for item in items.values() {
            ledger.count(item.holder, &item.template, i32::from(item.stack));
        }
        ledger
    }

    fn count(&mut self, holder: u32, template: &str, more: i32) {
        let key = (holder, template.to_string());
        let count = self.goods.entry(key.clone()).or_insert(0);
        *count += more;
        if *count == 0 {
            self.goods.remove(&key);
        }
    }

    /// Enters a deal that `trader` got. Nothing stops at 0 here.
    fn enter(&mut self, trader: &Trader, deal: Deal, items: &Items) {
        let template = |item: u32| items[&item].template.as_str();
        match deal {
            Deal::Buy(item) => {
                self.gold -= 1;
                self.count(trader.store, template(item), -1);
                self.count(PARTY, template(item), 1);
            }
            Deal::Sell(item) => {
                self.gold += 1;
                self.count(PARTY, template(item), -1);
                self.count(trader.store, template(item), 1);
            }
            Deal::Make => {
                self.components -= 1;
                self.count(PARTY, PART, 1);
            }
            Deal::Break(item) => {
                self.components += 1;
                self.count(PARTY, template(item), -1);
            }
        }
    }
}

/// Whether `notice` refuses a deal.
fn refuses(notice: &Notice) -> bool {
    matches!(
        notice,
        Notice::NoTrade
            | Notice::CannotAfford
            | Notice::NotForSale
            | Notice::CannotUse
            | Notice::Line(_)
    )
}

/// A universe with one player in each cell, who trades with the cell's store.
struct Market {
    universe: Universe,
    traders: Vec<Trader>,
    /// The [`PART`] that each store sells.
    offered: Vec<u32>,
    /// The items that the party has at first.
    owned: Vec<u32>,
    tick: u64,
}

impl Market {
    /// The party has `gold` credits, `components`, and `owned`, a template and a
    /// stack for each item. Every store has a [`GEM`] and a [`PART`].
    fn open(ids: &[CellId], [gold, components]: [i32; 2], owned: &[(&str, u16)]) -> Self {
        let facts = |template: &str, stacking| ItemFacts {
            cost: 1,
            stacking,
            ..ItemFacts::plain(template)
        };
        let recipe = Recipe {
            template: PART.into(),
            skill: 0,
            base_skill: workshop::REPAIR,
            group: 0,
            level: 0,
            align: 0,
        };
        let workshop = Workshop {
            tables: [(workshop::BENCH.to_string(), vec![recipe])].into(),
            ..Workshop::default()
        };
        let library = scripted([("counts", r#"IncrementGlobalNumber("RUNS", 1);"#)])
            .with_items(Catalog::new([facts(PART, 100), facts(GEM, 1)]))
            .with_workshop(workshop);
        let level = approved_tests::proving_ground().with_scripts(library);
        let cells: Vec<_> = ids.iter().map(|id| (*id, level.clone())).collect();
        let mut universe = universe(&cells, ids.len() as u8);
        step(&mut universe, 1);

        let mut traders = Vec::new();
        for (seat, cell) in (0..).map(Seat).zip(ids.iter().copied()) {
            let body = avatar(&mut universe, seat);
            if cell != ids[0] {
                move_over(&mut universe, body, ids[0], cell);
            }
            let store = STORE + u32::from(seat.0);
            universe.with_cell_script_state_mut(cell, |state| {
                state.trades.insert(body.0, trade(store));
            });
            traders.push(Trader {
                cell,
                seat,
                body: body.0,
                store,
            });
        }
        let made = universe.with_cell_script_state_mut(ids[0], |state| {
            (state.gold, state.components) = (gold, components);
            let mut make = |template: &str, holder, stack| {
                let id = FIRST_ITEM + state.next_item.take().expect("the cell has ids left");
                state.items.insert(id, item(template, holder, stack));
                id
            };
            let stores = traders.iter().map(|trader| trader.store);
            let offered = stores.map(|store| {
                make(GEM, store, 1);
                make(PART, store, 1)
            });
            let offered: Vec<u32> = offered.collect();
            let owned = owned.iter();
            let owned = owned.map(|(template, stack)| make(template, PARTY, *stack));
            (offered, owned.collect::<Vec<u32>>())
        });
        let (offered, owned) = made.expect("the first cell");
        step(&mut universe, 2);
        for cell in ids {
            universe.cell_mut(*cell).expect("active").take_notices();
        }
        Self {
            universe,
            traders,
            offered,
            owned,
            tick: 2,
        }
    }

    /// Every player does its deal of `deals` in the same tick. Returns who got
    /// it and the universe's hash. After the tick, every cell has what the party
    /// and the stores had before, changed by exactly the deals that were not
    /// refused.
    fn trade(&mut self, deals: &[Option<Deal>], reversed: bool) -> (Vec<bool>, SnapshotHash) {
        let before = &self.universe.campaign().scripts;
        let items = before.items.clone();
        let mut ledger = Ledger::of(before.gold, before.components, &items);
        let mut input = TickInput::default();
        for (trader, deal) in self.traders.iter().zip(deals) {
            input.insert(trader.seat, Command::default());
            if let Some(deal) = deal {
                input.act(trader.seat, trader.action(*deal));
            }
        }
        self.tick += 1;
        let authority = StepReason::Authority;
        let step = (self.universe).step_with_order(self.tick, &input, 8, authority, reversed);

        let mut got = Vec::new();
        for (trader, deal) in self.traders.iter().zip(deals) {
            let cell = self.universe.cell_mut(trader.cell).expect("active");
            let refused = cell.take_notices().iter().any(|(_, told)| refuses(told));
            let deal = deal.filter(|_| !refused);
            if let Some(deal) = deal {
                ledger.enter(trader, deal, &items);
            }
            got.push(deal.is_some());
        }
        for trader in &self.traders {
            let state = (self.universe.cell_script_state(trader.cell)).expect("active");
            let after = Ledger::of(state.gold, state.components, &state.items);
            let (cell, tick) = (trader.cell, self.tick);
            assert_eq!(after, ledger, "{cell:?}, tick {tick}, {deals:?}, {got:?}");
        }
        (got, step.universe_hash())
    }
}

/// Two players do a deal in the same tick. The cell with the higher number does
/// the tick again when the other took what it needs. A script of that cell then
/// ran in both tries and counts once, and what was queued before the tick
/// counts once.
#[test]
fn two_cells_cannot_take_the_same_thing() {
    type Picks = fn(&Market, usize) -> Deal;
    let buy: Picks = |market, who| Deal::Buy(market.offered[who]);
    let make: Picks = |_, _| Deal::Make;
    let sell_first: Picks = |market, _| Deal::Sell(market.owned[0]);
    let sell_own: Picks = |market, who| Deal::Sell(market.owned[who]);
    let break_first: Picks = |market, _| Deal::Break(market.owned[0]);

    let one_gem: &[(&str, u16)] = &[(GEM, 1)];
    let one_part: &[(&str, u16)] = &[(PART, 1)];
    let cases = [
        (
            "one credit for two buyers",
            [1, 0],
            &[][..],
            [buy, buy],
            [true, false],
            1,
        ),
        (
            "a credit for each buyer",
            [2, 0],
            &[],
            [buy, buy],
            [true, true],
            0,
        ),
        (
            "one component for two makers",
            [0, 1],
            &[],
            [make, make],
            [true, false],
            1,
        ),
        (
            "a component for each maker",
            [0, 2],
            &[],
            [make, make],
            [true, true],
            0,
        ),
        (
            "one gem sold twice",
            [0, 0],
            one_gem,
            [sell_first; 2],
            [true, false],
            1,
        ),
        (
            "a gem for each seller",
            [0, 0],
            &[(GEM, 1); 2],
            [sell_own; 2],
            [true, true],
            0,
        ),
        (
            "one gem sold and broken down",
            [0, 0],
            one_gem,
            [sell_first, break_first],
            [true, false],
            1,
        ),
        (
            "two of one stack sold",
            [0, 0],
            &[(PART, 2)],
            [sell_first; 2],
            [true, true],
            1,
        ),
        (
            "two added to one stack",
            [2, 0],
            one_part,
            [buy, buy],
            [true, true],
            0,
        ),
        (
            "the last one sold, another bought",
            [1, 0],
            one_part,
            [sell_first, buy],
            [true, true],
            1,
        ),
        (
            "another bought, the first one sold",
            [1, 0],
            one_part,
            [buy, sell_first],
            [true, true],
            1,
        ),
    ];
    for (name, purse, owned, picks, expected, redone) in cases {
        for reversed in [false, true] {
            let mut market = Market::open(&[A, B], purse, owned);
            assert_eq!(
                market.universe.redone_ticks(),
                0,
                "{name}, before the deals"
            );
            run_script(&mut market.universe, B, "counts", MODULE);
            let more = CampaignIntent::AddGlobalNumber {
                name: "QUEUED".into(),
                delta: 1,
            };
            assert!(market.universe.queue_cell_intent(B, more));
            let deals = [0, 1].map(|who| Some(picks[who](&market, who)));
            let (got, _) = market.trade(&deals, reversed);
            assert_eq!(got, expected, "{name}");
            assert_eq!(market.universe.redone_ticks(), redone, "{name}");
            let numbers = &market.universe.campaign().scripts.numbers;
            let counted = ["RUNS", "QUEUED"].map(|name| global(numbers, name).copied());
            assert_eq!(counted, [Some(1); 2], "{name}");
        }
    }
}

/// The party gets its first item of a kind in two cells in the same tick. It
/// then has one stack of two, as when both came in one cell.
#[test]
fn two_first_items_of_a_kind_are_one_stack() {
    for reversed in [false, true] {
        let mut market = Market::open(&[A, B], [2, 0], &[]);
        let deals = [0, 1].map(|who| Some(Deal::Buy(market.offered[who])));
        assert_eq!(market.trade(&deals, reversed).0, [true; 2]);
        assert_eq!(market.universe.redone_ticks(), 0);
        let items = &market.universe.campaign().scripts.items;
        let stacks: Vec<_> = items.held_by(PARTY).map(|(_, item)| item.stack).collect();
        assert_eq!(stacks, [2]);
    }
}

/// Scripts in two cells change the same global in one tick, by number, name in
/// any case, text or place, or each its own. Where they change the same one,
/// the second cell does the tick again, so that everything ends as when the
/// scripts ran in one cell, one after the other.
#[test]
fn a_global_is_changed_in_one_cell_at_a_time() {
    let counts = r#"SetGlobalNumber("KILLS", GetGlobalNumber("KILLS") + 1);"#;
    let counts_too = r#"SetGlobalNumber("kills", GetGlobalNumber("kills") + 1);"#;
    let adds = r#"IncrementGlobalNumber("KILLS", 1);"#;
    let third = r#"IncrementGlobalNumber("KILLS", 1);
        if (GetGlobalNumber("KILLS") == 1) { GiveGoldToCreature(OBJECT_SELF, 100); }"#;
    let reward = r#"if (!GetGlobalBoolean("DONE")) {
        SetGlobalBoolean("DONE", 1); GiveGoldToCreature(OBJECT_SELF, 100); }"#;
    let writes = r#"SetGlobalString("TEXT", GetGlobalString("TEXT") + "a");"#;
    let marks = r#"SetGlobalLocation("PLACE", GetLocation(OBJECT_SELF));"#;
    let other = r#"SetGlobalNumber("OTHER", 5);"#;
    let same = r#"SetGlobalNumber("KILLS", 0); SetGlobalBoolean("DONE", 0);"#;
    let there_and_back = r#"SetGlobalNumber("KILLS", GetGlobalNumber("KILLS"));"#;
    for (scripts, redone) in [
        ([counts, counts], 1),
        ([counts, counts_too], 1),
        ([counts, adds], 1),
        ([adds, adds], 1),
        ([third, third], 1),
        ([reward, reward], 1),
        ([writes, writes], 1),
        ([marks, marks], 1),
        ([counts, other], 0),
        ([reward, counts], 0),
        ([counts, same], 0),
        ([same, there_and_back], 0),
    ] {
        let run = |cells: [CellId; 2], reversed: bool| {
            let [first, second] = scripts;
            let library = scripted([("first", first), ("second", second)]);
            let level = approved_tests::proving_ground().with_scripts(library);
            let mut universe = universe(&[(A, level.clone()), (B, level)], 2);
            step(&mut universe, 1);
            let players = [0, 1].map(|seat| avatar(&mut universe, Seat(seat)));
            if cells[1] == B {
                move_over(&mut universe, players[1], A, B);
            }
            step(&mut universe, 2);
            for ((cell, name), player) in cells.into_iter().zip(["first", "second"]).zip(players) {
                run_script(&mut universe, cell, name, ObjectId(player.0));
            }
            for tick in 3..5 {
                let input = TickInput::default();
                universe.step_with_order(tick, &input, 8, StepReason::Authority, reversed);
            }
            let state = &universe.campaign().scripts;
            let globals = (
                global(&state.numbers, "KILLS").copied().unwrap_or(0),
                global(&state.booleans, "DONE").copied().unwrap_or(false),
                global(&state.strings, "TEXT").cloned(),
            );
            let place = global(&state.places, "PLACE").copied();
            (
                globals,
                state.gold,
                place.is_some(),
                universe.redone_ticks(),
            )
        };
        let (globals, gold, place, _) = run([A, A], false);
        for reversed in [false, true] {
            let expected = (globals.clone(), gold, place, redone);
            assert_eq!(run([A, B], reversed), expected, "{scripts:?}");
        }
    }
}

/// A creature whose template the cell's level does not have, such as one that
/// came from another module, is still itself after its cell did a tick again.
#[test]
fn a_visitor_keeps_its_facts_in_a_tick_done_again() {
    let mut market = Market::open(&[A, B], [1, 0], &[]);
    let visitor = commoner(&mut market.universe, B);
    let deals = [0, 1].map(|who| Some(Deal::Buy(market.offered[who])));
    market.trade(&deals, false);
    assert_eq!(market.universe.redone_ticks(), 1);
    let tag = market.universe.cell_instance_tag(B, visitor);
    assert_eq!(tag.as_deref(), Some("COMMONER"));
}

/// Random deals of the players in `ids`, who share a small purse. The universe
/// ends each tick the same, whether each cell steps on a thread of its own or
/// one steps after the other, the last one first. Returns how many deals the
/// players got, how many were refused, and how many ticks were done again.
fn random_deals(seed: u64, ids: &[CellId], ticks: u64) -> [u64; 3] {
    let open = || Market::open(ids, [2, 2], &[(GEM, 1), (GEM, 1), (PART, 2)]);
    let (mut forward, mut backward) = (open(), open());
    forward.universe.set_threads(ids.len());
    let rng = &mut SimRng::new(seed, 11);
    let [mut done, mut refused] = [0, 0];
    for _ in 0..ticks {
        let items = &forward.universe.campaign().scripts.items;
        let traders = forward.traders.iter();
        let deals: Vec<_> = traders.map(|who| Deal::pick(rng, who, items)).collect();
        let outcome = forward.trade(&deals, false);
        assert_eq!(outcome, backward.trade(&deals, true), "{deals:?}");
        let got = outcome.0.iter().filter(|got| **got).count() as u64;
        done += got;
        refused += deals.iter().flatten().count() as u64 - got;
    }
    [done, refused, forward.universe.redone_ticks()]
}

#[test]
fn random_deals_in_several_cells_add_up() {
    for seed in 0..6 {
        for ids in [&[A, B][..], &[A, B, C]] {
            let counts = random_deals(seed, ids, 400);
            assert!(counts.iter().all(|count| *count > 20), "{counts:?}");
        }
    }
}

/// Experiment E5 of the plan for Milestone 4.
#[test]
#[ignore = "takes many minutes"]
fn a_million_ticks_of_deals_add_up() {
    let begin = std::time::Instant::now();
    let [done, refused, redone] = random_deals(1, &[A, B], 1_000_000);
    println!(
        "1,000,000 ticks in {:.0} s: {done} deals, {refused} refused, {redone} ticks done again",
        begin.elapsed().as_secs_f64()
    );
}
