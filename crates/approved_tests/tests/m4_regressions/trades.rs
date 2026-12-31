//! What the party, a group of players or everybody has is taken once, also when players in
//! several cells reach for it in the same tick. The cell with the higher number then does the
//! tick again with what is left.

use std::collections::BTreeMap;
use std::sync::Arc;

use script_ncs::vm::ObjectId;
use sim::action::{Action, Workbench};
use sim::hooks::{Hooks, ModHooks};
use sim::inventory::workshop::{self, Recipe, Workshop};
use sim::inventory::{Catalog, FIRST_ITEM, ItemFacts, Items, PARTY, Terms, Trade};
use sim::notice::Notice;
use sim::rng::SimRng;
use sim::script::mods::group_holder;
use sim::script::{MODULE, State, global};
use sim::{
    CampaignIntent, CellId, Command, Seat, SessionRules, SimId, SnapshotHash, StepReason,
    TickInput, Universe,
};
use sim_core::campaign::{Belonging, ModRequest, Request};
use sim_core::faction::FactionRequest;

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

/// Whose money and items the players use.
#[derive(Debug, Clone, Copy)]
enum Shared {
    /// Those of the party, as in KOTOR.
    Party,
    /// Those of everybody in the universe.
    World,
    /// Those of their group. The numbers are the groups of the players.
    Groups(&'static [u32]),
}

impl Shared {
    fn rules(self) -> SessionRules {
        let belongs = match self {
            Shared::World => Belonging::World,
            Shared::Party | Shared::Groups(_) => Belonging::Group,
        };
        SessionRules {
            credits: belongs,
            items: belongs,
            experience: belongs,
            ..SessionRules::default()
        }
    }

    fn groups(self) -> &'static [u32] {
        match self {
            Shared::Party | Shared::World => &[],
            Shared::Groups(groups) => groups,
        }
    }
}

/// A project with these rules. The game carries out only what a mod of the project asks for, so it
/// has one mod. Its number is 0.
struct Project(SessionRules);

impl ModHooks for Project {
    fn hooks(&self) -> Hooks {
        Hooks {
            session: self.0,
            mod_ids: [(0, "groups".to_string())].into(),
            ..Hooks::default()
        }
    }

    fn digest(&self) -> [u8; 32] {
        [0x51; 32]
    }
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
    fn pick(rng: &mut SimRng, trader: &Trader, state: &State) -> Option<Deal> {
        let items = &state.items;
        let mut from = |holder: u32| {
            let held: Vec<u32> = items.held_ids(holder).collect();
            let at = rng.below(held.len().max(1) as u32) as usize;
            held.get(at).copied()
        };
        let (offered, owned) = (from(trader.store), from(trader.holder(state)));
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
    /// Who has the money and the items that this player uses.
    fn holder(&self, state: &State) -> u32 {
        let [payer, pack] = [state.payer(self.body), state.pack_of(self.body)];
        assert_eq!(payer, pack);
        pack
    }

    /// A mod asks for this group for the player.
    fn asks_for(&self, universe: &mut Universe, group: u32) -> bool {
        let who = SimId(self.body);
        let request = ModRequest {
            mod_index: 0,
            cell: self.cell,
            request: Request::Faction(FactionRequest::Group { who, group }),
        };
        universe.queue_cell_intent(self.cell, CampaignIntent::ModRequest(request))
    }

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

/// The groups that the checks use. Group 0 is the party.
const GROUPS: [u32; 3] = [0, 1, 2];

/// The credits and the components of the players, and how many items of each template every
/// holder has.
#[derive(Debug, Clone, Default, PartialEq)]
struct Ledger {
    /// By holder. A holder without credits and components is not in it.
    money: BTreeMap<u32, [i32; 2]>,
    goods: BTreeMap<(u32, String), i32>,
}

impl Ledger {
    fn of(state: &State) -> Self {
        let mut ledger = Self::default();
        for holder in GROUPS.map(group_holder) {
            let components = match holder {
                PARTY => state.components,
                _ => state.hoards.get(&holder).map_or(0, |hoard| hoard.0),
            };
            ledger.pay(holder, [state.gold_of(holder), components]);
        }
        for item in state.items.values() {
            ledger.count(item.holder, &item.template, i32::from(item.stack));
        }
        ledger
    }

    fn pay(&mut self, holder: u32, more: [i32; 2]) {
        let money = self.money.entry(holder).or_default();
        *money = [money[0] + more[0], money[1] + more[1]];
        if *money == [0; 2] {
            self.money.remove(&holder);
        }
    }

    fn count(&mut self, holder: u32, template: &str, more: i32) {
        let key = (holder, template.to_string());
        let count = self.goods.entry(key.clone()).or_insert(0);
        *count += more;
        if *count == 0 {
            self.goods.remove(&key);
        }
    }

    /// Enters a deal that `trader` got, who uses the things of `holder`. Nothing stops at 0 here.
    fn enter(&mut self, (trader, holder): (&Trader, u32), deal: Deal, items: &Items) {
        let template = |item: u32| items[&item].template.as_str();
        match deal {
            Deal::Buy(item) => {
                self.pay(holder, [-1, 0]);
                self.count(trader.store, template(item), -1);
                self.count(holder, template(item), 1);
            }
            Deal::Sell(item) => {
                self.pay(holder, [1, 0]);
                self.count(holder, template(item), -1);
                self.count(trader.store, template(item), 1);
            }
            Deal::Make => {
                self.pay(holder, [0, -1]);
                self.count(holder, PART, 1);
            }
            Deal::Break(item) => {
                self.pay(holder, [0, 1]);
                self.count(holder, template(item), -1);
            }
        }
    }

    /// Everything that `from` has goes to `to`.
    fn hand_over(&mut self, from: u32, to: u32) {
        let money = self.money.get(&from).copied().unwrap_or([0; 2]);
        self.pay(from, money.map(|own| -own));
        self.pay(to, money);
        let goods: Vec<_> = self.goods.clone().into_iter().collect();
        for ((_, template), count) in goods.iter().filter(|((holder, _), _)| *holder == from) {
            self.count(from, template, -count);
            self.count(to, template, *count);
        }
    }

    /// What the things of a group are worth together. A credit, a component and an item are worth
    /// the same, so no deal changes it.
    fn worth(&self, holder: u32) -> i32 {
        let money = self.money.get(&holder).copied().unwrap_or([0; 2]);
        let goods = self.goods.iter().filter(|((of, _), _)| *of == holder);
        money.iter().sum::<i32>() + goods.map(|(_, count)| count).sum::<i32>()
    }

    /// The worth of what all players have.
    fn total(&self) -> i32 {
        GROUPS
            .map(|group| self.worth(group_holder(group)))
            .iter()
            .sum()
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
    /// The group of each player.
    groups: Vec<u32>,
    /// The [`PART`] that each store sells.
    offered: Vec<u32>,
    /// The items that the first player can use at first.
    owned: Vec<u32>,
    tick: u64,
}

impl Market {
    /// The party, or each group of the players, has `gold` credits, `components`, and `owned`, a
    /// template and a stack for each item. Every store has a [`GEM`] and a [`PART`].
    fn open(
        ids: &[CellId],
        shared: Shared,
        [gold, components]: [i32; 2],
        owned: &[(&str, u16)],
    ) -> Self {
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
        let level = match shared {
            Shared::Party => level,
            Shared::World | Shared::Groups(_) => {
                level.with_mods(Some(Arc::new(Project(shared.rules()))))
            }
        };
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
        for (trader, group) in traders.iter().zip(shared.groups()) {
            assert!(trader.asks_for(&mut universe, *group));
        }
        universe.flush_pending_intents();
        for (trader, group) in traders.iter().zip(shared.groups()) {
            let state = universe.cell_script_state(trader.cell).expect("active");
            assert_eq!(trader.holder(state), group_holder(*group), "{trader:?}");
        }
        let made = universe.with_cell_script_state_mut(ids[0], |state| {
            let mut holders = Vec::new();
            for trader in &traders {
                let holder = trader.holder(state);
                if !holders.contains(&holder) {
                    holders.push(holder);
                }
            }
            for holder in &holders {
                state.add_gold(*holder, gold - state.gold_of(*holder));
                match *holder {
                    PARTY => state.components = components,
                    _ => drop(state.hoards.insert(*holder, (components, 0))),
                }
            }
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
            let mut all = Vec::new();
            for holder in holders {
                let owned = owned.iter();
                all.extend(owned.map(|(template, stack)| make(template, holder, *stack)));
            }
            all.truncate(owned.len());
            (offered, all)
        });
        let (offered, owned) = made.expect("the first cell");
        step(&mut universe, 2);
        for cell in ids {
            universe.cell_mut(*cell).expect("active").take_notices();
        }
        let groups = traders
            .iter()
            .zip(shared.groups().iter().chain(std::iter::repeat(&0)));
        let groups = groups.map(|(_, group)| *group).collect();
        Self {
            universe,
            traders,
            groups,
            offered,
            owned,
            tick: 2,
        }
    }

    /// The campaign as the first cell has it.
    fn state(&self) -> &State {
        let state = self.universe.cell_script_state(self.traders[0].cell);
        state.expect("active")
    }

    /// The player `who` goes into another group between two ticks. A player who is the last one
    /// of a group takes everything along, and others bring nothing.
    fn change_group(&mut self, who: usize, group: u32) {
        let mut ledger = Ledger::of(self.state());
        assert!(self.traders[who].asks_for(&mut self.universe, group));
        self.universe.flush_pending_intents();
        let was = std::mem::replace(&mut self.groups[who], group);
        if !self.groups.contains(&was) {
            ledger.hand_over(group_holder(was), group_holder(group));
        }
        for trader in &self.traders {
            let state = (self.universe.cell_script_state(trader.cell)).expect("active");
            assert_eq!(Ledger::of(state), ledger, "{who} from {was} to {group}");
        }
    }

    /// Every player does its deal of `deals` in the same tick. Returns who got
    /// it and the universe's hash. After the tick, every cell has what the players
    /// and the stores had before, changed by exactly the deals that were not
    /// refused.
    fn trade(&mut self, deals: &[Option<Deal>], reversed: bool) -> (Vec<bool>, SnapshotHash) {
        let before = self.state();
        let items = before.items.clone();
        let mut ledger = Ledger::of(before);
        let holders: Vec<u32> = (self.traders.iter())
            .map(|trader| trader.holder(before))
            .collect();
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
        for ((trader, holder), deal) in self.traders.iter().zip(holders).zip(deals) {
            let cell = self.universe.cell_mut(trader.cell).expect("active");
            let refused = cell.take_notices().iter().any(|(_, told)| refuses(told));
            let deal = deal.filter(|_| !refused);
            if let Some(deal) = deal {
                ledger.enter((trader, holder), deal, &items);
            }
            got.push(deal.is_some());
        }
        for trader in &self.traders {
            let state = (self.universe.cell_script_state(trader.cell)).expect("active");
            let after = Ledger::of(state);
            let (cell, tick) = (trader.cell, self.tick);
            assert_eq!(after, ledger, "{cell:?}, tick {tick}, {deals:?}, {got:?}");
        }
        (got, step.universe_hash())
    }
}

/// Two players do a deal in the same tick with what the party, their group or everybody has. The
/// cell with the higher number does the tick again when the other took what it needs. A script of
/// that cell then ran in both tries and counts once, and what was queued before the tick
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
        let shared = [Shared::Party, Shared::World, Shared::Groups(&[2, 2])];
        for (shared, reversed) in shared.into_iter().flat_map(|of| [(of, false), (of, true)]) {
            let name = format!("{name}, {shared:?}");
            let mut market = Market::open(&[A, B], shared, purse, owned);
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
        let mut market = Market::open(&[A, B], Shared::Party, [2, 0], &[]);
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
    let mut market = Market::open(&[A, B], Shared::Party, [1, 0], &[]);
    let visitor = commoner(&mut market.universe, B);
    let deals = [0, 1].map(|who| Some(Deal::Buy(market.offered[who])));
    market.trade(&deals, false);
    assert_eq!(market.universe.redone_ticks(), 1);
    let tag = market.universe.cell_instance_tag(B, visitor);
    assert_eq!(tag.as_deref(), Some("COMMONER"));
}

/// Two players in the same tick, each with the last credit of their own group. Neither takes
/// anything from the other, so both get what they want at once.
#[test]
fn two_groups_do_not_wait_for_each_other() {
    for reversed in [false, true] {
        let mut market = Market::open(&[A, B], Shared::Groups(&[1, 2]), [1, 0], &[]);
        let deals = [0, 1].map(|who| Some(Deal::Buy(market.offered[who])));
        assert_eq!(market.trade(&deals, reversed).0, [true; 2]);
        assert_eq!(market.universe.redone_ticks(), 0);
        let state = market.state();
        assert_eq!(
            [1, 2].map(|group| state.gold_of(group_holder(group))),
            [0; 2]
        );
    }
}

/// After so many ticks a player of the random deals goes into another group.
const GROUP_TICKS: u64 = 25;

/// Random deals of the players in `ids`, who have a small purse together or one for each group.
/// Players with groups change them at random too. The universe
/// ends each tick the same, whether each cell steps on a thread of its own or
/// one steps after the other, the last one first. At the end all players together have as much as
/// at the beginning. Returns how many deals the
/// players got, how many were refused, and how many ticks were done again.
fn random_deals(seed: u64, ids: &[CellId], shared: Shared, ticks: u64) -> [u64; 3] {
    let open = || Market::open(ids, shared, [2, 2], &[(GEM, 1), (GEM, 1), (PART, 2)]);
    let (mut forward, mut backward) = (open(), open());
    forward.universe.set_threads(ids.len());
    let begin = Ledger::of(forward.state());
    let rng = &mut SimRng::new(seed, 11);
    let [mut done, mut refused] = [0, 0];
    for tick in 0..ticks {
        if !shared.groups().is_empty() && tick % GROUP_TICKS == GROUP_TICKS - 1 {
            let who = rng.below(ids.len() as u32) as usize;
            let group = GROUPS[rng.below(GROUPS.len() as u32) as usize];
            forward.change_group(who, group);
            backward.change_group(who, group);
        }
        let state = forward.state();
        let traders = forward.traders.iter();
        let deals: Vec<_> = traders.map(|who| Deal::pick(rng, who, state)).collect();
        let outcome = forward.trade(&deals, false);
        assert_eq!(outcome, backward.trade(&deals, true), "{deals:?}");
        let got = outcome.0.iter().filter(|got| **got).count() as u64;
        done += got;
        refused += deals.iter().flatten().count() as u64 - got;
    }
    let end = Ledger::of(forward.state());
    assert_eq!(end.total(), begin.total(), "{begin:?}, {end:?}");
    [done, refused, forward.universe.redone_ticks()]
}

#[test]
fn random_deals_in_several_cells_add_up() {
    let kinds = [
        (Shared::Party, 6),
        (Shared::World, 2),
        (Shared::Groups(&[1, 1, 2]), 2),
        (Shared::Groups(&[1, 2, 2]), 2),
    ];
    for (shared, seeds) in kinds {
        for (seed, ids) in (0..seeds).flat_map(|seed| [(seed, &[A, B][..]), (seed, &[A, B, C])]) {
            let counts = random_deals(seed, ids, shared, 400);
            let is_enough = counts.iter().all(|count| *count > 20);
            assert!(is_enough, "{shared:?}, {ids:?}, {counts:?}");
        }
    }
}

/// Two groups that never change have as much at the end as at the beginning, each for itself.
#[test]
fn each_group_keeps_what_it_has() {
    let shared = Shared::Groups(&[1, 1, 2]);
    let mut market = Market::open(&[A, B, C], shared, [2, 2], &[(GEM, 1), (PART, 2)]);
    let worth = |market: &Market| {
        let ledger = Ledger::of(market.state());
        GROUPS.map(|group| ledger.worth(group_holder(group)))
    };
    assert_eq!(worth(&market), [0, 7, 7]);
    let rng = &mut SimRng::new(3, 11);
    for _ in 0..400 {
        let state = market.state();
        let traders = market.traders.iter();
        let deals: Vec<_> = traders.map(|who| Deal::pick(rng, who, state)).collect();
        market.trade(&deals, false);
    }
    assert_eq!(worth(&market), [0, 7, 7]);
}

/// Runs so many random deals for experiment E5 and prints how many there were.
fn measure_deals(name: &str, ids: &[CellId], shared: Shared, ticks: u64) {
    let begin = std::time::Instant::now();
    let [done, refused, redone] = random_deals(1, ids, shared, ticks);
    let seconds = begin.elapsed().as_secs_f64();
    println!(
        "{name}, {ticks} ticks in {seconds:.0} s: {done} deals, {refused} refused, {redone} \
         ticks done again"
    );
}

/// Experiment E5 of the plan for Milestone 4.
#[test]
#[ignore = "takes many minutes"]
fn a_million_ticks_of_deals_add_up() {
    measure_deals("the party", &[A, B], Shared::Party, 1_000_000);
}

/// The same with the purse of everybody in the universe, and with the purses of two groups whose
/// players change at random.
#[test]
#[ignore = "takes many minutes"]
fn many_deals_of_two_groups_and_of_the_world_add_up() {
    measure_deals("the world", &[A, B], Shared::World, 200_000);
    let groups = Shared::Groups(&[1, 1, 2]);
    measure_deals("two groups", &[A, B, C], groups, 200_000);
}
