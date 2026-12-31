//! Checks of what belongs to a group of players and to everybody in the universe
//! (`[session.belongs_to]`, `set_group` of `kjk.faction@1`): the credits, the items and the
//! experience.

use std::collections::BTreeMap;
use std::sync::Arc;

use script_ncs::catalog::Catalog as Routines;
use script_ncs::vm::ObjectId;
use sim_core::campaign::{
    AbsentRule, Belonging, Good, Leg, MOST_PURSES, Owner, PurseId, Request, SessionRules, Trade,
};
use sim_core::events::topics;
use sim_core::faction::FactionRequest;
use sim_core::{InternId, SimId};

use super::containers::container;
use crate::action::Action;
use crate::input::Seat;
use crate::inventory::PARTY;
use crate::module::Placement;
use crate::notice::Notice;
use crate::pazaak::{Card, Match, Move};
use crate::probe::mod_game::{Game, Profile, TICK_MS, asking, catalog};
use crate::probe::{Checks, check, library};
use crate::script::mods::{LAST_GROUP, Shares, group_holder, refusals};
use crate::script::{Pending, State};
use crate::{Level, WorldConfig};

/// The players of most checks, and the two groups that they make.
const SEATS: u8 = 4;
const REDS: u32 = 5;
const BLUES: u32 = 6;

pub fn probes() -> Checks {
    vec![
        ("purses, items and experience of groups", groups()),
        ("a group with a player who is away", away()),
        ("scripts, loot and pazaak in a group", in_play()),
        ("things of everybody", world()),
        ("another rule about whom things belong to", other_rules()),
        ("an older save with groups", older_save()),
        ("groups that a mod makes up", made_up()),
    ]
}

fn rules_of(belongs: Belonging) -> SessionRules {
    SessionRules {
        credits: belongs,
        items: belongs,
        experience: belongs,
        ..SessionRules::default()
    }
}

/// A second currency.
fn favours(owner: Owner) -> PurseId {
    PurseId {
        owner,
        currency: InternId::of("favours"),
    }
}

/// The players of the shop. The party has 1,000 credits, 3 gems, 10 components, 4 chemicals and
/// 1,000 points of experience.
fn game(session: SessionRules) -> Result<Game, String> {
    begin(Game::new(SEATS, session)?)
}

fn begin(mut game: Game) -> Result<Game, String> {
    let first = game.world.script_state().payer(game.players[0].0);
    let pack = game.world.script_state().pack_of(game.players[0].0);
    game.give(pack, "gem", 3, false)?;
    change(&mut game, |state| {
        let missing = 1_000 - state.gold_of(first);
        state.add_gold(first, missing);
        state.set_xp(state.first_learner(), 1_000);
        match pack {
            PARTY => (state.components, state.chemicals) = (10, 4),
            _ => drop(state.hoards.insert(pack, (10, 4))),
        }
    });
    game.steps(2);
    Ok(game)
}

fn change(game: &mut Game, how: impl FnOnce(&mut State)) {
    let mut state = game.world.script_state().clone();
    how(&mut state);
    game.world.set_script_state(state);
}

/// A mod puts the player into the group. The answer is the reason when it is refused.
fn joins(game: &mut Game, player: usize, group: u32) -> String {
    let who = game.players[player];
    game.heard();
    game.ask(Request::Faction(FactionRequest::Group { who, group }));
    game.steps(2);
    let heard = game.heard();
    let refused = (heard.iter()).find(|(topic, _)| topic == topics::CHANGE_REFUSED);
    let reason = refused.and_then(|(_, facts)| facts.rsplit_once("reason="));
    reason.map_or_else(String::new, |(_, why)| why.to_string())
}

/// A mod pays `amount` to an owner.
fn pays(game: &mut Game, to: Owner, amount: u32) {
    let good = Good::Money {
        currency: sim_core::campaign::credits(),
        amount,
    };
    let leg = Leg {
        from: None,
        to: Some(to),
        good,
    };
    game.ask(Request::Trade(Trade {
        number: 1,
        actor: game.players[0],
        legs: vec![leg],
    }));
    game.steps(2);
}

/// What one player can use: the credits, the gems, the components and chemicals, and the
/// experience.
type Has = (i32, u32, (i32, i32), i32);

/// What each player can use, as the campaign says.
fn all(game: &Game) -> Vec<Has> {
    let state = game.world.script_state();
    let one = |who: &SimId| {
        let pack = state.pack_of(who.0);
        let stock = match pack {
            PARTY => (state.components, state.chemicals),
            _ => state.hoards.get(&pack).copied().unwrap_or((0, 0)),
        };
        (
            state.gold_of(state.payer(who.0)),
            game.count(pack, "gem"),
            stock,
            state.xp(state.learner(who.0)),
        )
    };
    game.players.iter().map(one).collect()
}

/// The same credits, gems and experience as the screens of the players show them.
fn is_shown(game: &Game) -> bool {
    let goods = &game.last.goods;
    let shown = |(seat, who): (u8, &SimId)| {
        let pack = goods.pack_of(who.0);
        let gems = goods.carried(pack).map(|(_, item)| (&item.template, item));
        let gems = gems.filter(|(template, _)| *template == "gem");
        (
            goods.credits(Seat(seat)),
            gems.map(|(_, item)| u32::from(item.stack.max(1))).sum(),
            game.last.progress.xp_of(*who),
        )
    };
    let kept = all(game)
        .into_iter()
        .map(|(gold, gems, _, xp)| (gold, gems, xp));
    (0..).zip(&game.players).map(shown).eq(kept)
}

/// All credits, favours, gems and components of the campaign, whoever has them.
fn total(game: &Game) -> [i64; 4] {
    let state = game.world.script_state();
    let money = |of: &dyn Fn(&PurseId) -> bool| -> i64 {
        let purses = state.mods.money.iter().filter(|(purse, _)| of(purse));
        purses.map(|(_, amount)| amount).sum()
    };
    let credits = sim_core::campaign::credits();
    let gems = state.items.values().filter(|item| item.template == "gem");
    let hoards = state.hoards.values().map(|(components, _)| *components);
    [
        i64::from(state.gold) + money(&|purse| purse.currency == credits),
        money(&|purse| purse.currency != credits),
        gems.map(|item| i64::from(item.stack.max(1))).sum(),
        i64::from(state.components + hoards.sum::<i32>()),
    ]
}

/// Two of four players make a group. They bring nothing along and leave nothing behind for
/// themselves, and the last one takes everything along. A save keeps it.
fn groups() -> Result<String, String> {
    let mut game = game(SessionRules::default())?;
    let party: Has = (1_000, 3, (10, 4), 1_000);
    let mut wrong = Vec::new();
    let expect = |wrong: &mut Vec<String>, game: &Game, what: &str, wanted: [Has; 4]| {
        if all(game) != wanted || !is_shown(game) {
            wrong.push(format!(
                "{what}: {:?}, shown {}, wanted {wanted:?}",
                all(game),
                is_shown(game)
            ));
        }
    };
    expect(&mut wrong, &game, "one party", [party; 4]);
    joins(&mut game, 1, REDS);
    joins(&mut game, 2, REDS);
    let empty = (0, 0, (0, 0), 1_000);
    expect(
        &mut wrong,
        &game,
        "a new group",
        [party, empty, empty, party],
    );

    // The group gets money, another currency and gems.
    pays(&mut game, Owner::Group(REDS), 300);
    change(&mut game, |state| {
        state.add_money(favours(Owner::Group(REDS)), 7);
    });
    game.give(group_holder(REDS), "gem", 2, false)?;
    game.steps(2);
    let reds = (300, 2, (0, 0), 1_000);
    expect(
        &mut wrong,
        &game,
        "money for the group",
        [party, reds, reds, party],
    );

    // Both players of the group buy from the store and pay with the purse of the group. The gem
    // of the party is not theirs.
    game.give(game.store.0, "medpac", 10, true)?;
    for player in [1, 2] {
        game.open_store(game.players[player]);
    }
    let state = game.world.script_state();
    let medpac = state.items.held_by(game.store.0).next();
    let medpac = medpac.ok_or("no medpac")?.0;
    let gem = state.items.held_by(PARTY).next().ok_or("no gem")?.0;
    let store = game.store.0;
    game.told();
    let buy = Action::Buy {
        store,
        item: medpac,
    };
    game.step([(1, buy.clone()), (2, buy)]);
    game.step([(1, Action::Sell { store, item: gem })]);
    let told = game.told();
    if !told.contains(&(Seat(1), Notice::NotForSale)) {
        wrong.push(format!("the gem of the party was for sale: {told:?}"));
    }
    let medpacs = [REDS, 0].map(|group| game.count(group_holder(group), "medpac"));
    if medpacs != [2, 0] {
        wrong.push(format!("the group and the party have {medpacs:?} medpacs"));
    }
    let reds = (300 - 2 * 11, 2, (0, 0), 1_000);
    expect(&mut wrong, &game, "the store", [party, reds, reds, party]);

    // Experience of the group is its own too.
    change(&mut game, |state| {
        state.set_xp(group_holder(REDS), 1_200);
    });
    game.steps(1);
    game.reload()?;
    game.steps(2);
    let reds = (reds.0, 2, (0, 0), 1_200);
    expect(&mut wrong, &game, "a save", [party, reds, reds, party]);

    // The first one leaves and takes nothing along. The last one takes everything into another
    // group, and from there to the party.
    let before = total(&game);
    joins(&mut game, 1, 0);
    let more = (1_000, 3, (10, 4), 1_200);
    expect(&mut wrong, &game, "one leaves", [more, more, reds, more]);
    joins(&mut game, 2, BLUES);
    expect(&mut wrong, &game, "another group", [more, more, reds, more]);
    let left = game.money(Owner::Group(REDS));
    let went = (game.world.script_state()).money(favours(Owner::Group(BLUES)));
    if (left, went) != (0, 7) {
        wrong.push(format!("{left} credits stayed, and {went} favours went"));
    }
    joins(&mut game, 2, 0);
    let both = (1_000 + reds.0, 5, (10, 4), 1_200);
    expect(&mut wrong, &game, "one party again", [both; 4]);

    // Everybody goes into one group. The last one takes along what the party had.
    for player in 0..4 {
        joins(&mut game, player, BLUES);
    }
    expect(&mut wrong, &game, "everybody in a group", [both; 4]);
    let party = game.world.script_state().gold;
    if party != 0 || total(&game) != before {
        wrong.push(format!(
            "the party has {party} credits left, and all together {:?} instead of {before:?}",
            total(&game)
        ));
    }
    if wrong.is_empty() {
        Ok(format!(
            "two of four players had 300 credits of their own and spent 22 of them. At the end everybody has {both:?}"
        ))
    } else {
        Err(wrong.join(". "))
    }
}

/// A player of a group is away while the other one leaves the group. The purse waits for the
/// player.
fn away() -> Result<String, String> {
    let mut game = game(SessionRules {
        absent: AbsentRule::Disappears,
        ..SessionRules::default()
    })?;
    for player in [1, 2] {
        joins(&mut game, player, REDS);
    }
    pays(&mut game, Owner::Group(REDS), 300);
    let ticks = rules::DEFAULTS.party.seats.keep_ms / u64::from(TICK_MS) + 10;
    for _ in 0..ticks {
        game.step_of(&[0, 1, 3]);
    }
    let is_away = game.last.absence(Seat(2)).is_some();
    let who = game.players[1];
    game.ask(Request::Faction(FactionRequest::Group { who, group: 0 }));
    for _ in 0..3 {
        game.step_of(&[0, 1, 3]);
    }
    let waits = game.money(Owner::Group(REDS));
    game.reload()?;
    for _ in 0..3 {
        game.step_of(&[0, 1, 3]);
    }
    let loaded = game.money(Owner::Group(REDS));
    game.steps(3);
    let credits = [0, 1, 2, 3].map(|seat| game.credits(seat));
    check(
        is_away && (waits, loaded) == (300, 300) && credits == [1_000, 1_000, 300, 1_000],
        format!(
            "the player is away: {is_away}. The purse has {waits} credits while its last player is away, and {loaded} after a load. Then the players have {credits:?}"
        ),
    )
}

/// The first player is in a group of their own. A script gives and takes credits, items and
/// experience, the player empties a container with credits in it, and bets in a game of pazaak.
fn in_play() -> Result<String, String> {
    const GAME: &str = r#"
// 0
object GetFirstPC();
// 1
int GetGold(object oTarget=OBJECT_SELF);
// 2
void GiveGoldToCreature(object oCreature, int nGP);
// 3
void TakeGoldFromCreature(int nAmount, object oCreatureToTakeFrom, int bDestroy=FALSE);
// 4
object CreateItemOnObject(string sItemTemplate, object oTarget=OBJECT_SELF, int nStackSize=1);
// 5
void GiveXPToCreature(object oCreature, int nXpAmount);
// 6
void SetGlobalNumber(string sIdentifier, int nValue);
"#;
    const SCRIPT: &str = r#"void main() {
    object oPC = GetFirstPC();
    SetGlobalNumber("BEFORE", GetGold(oPC));
    GiveGoldToCreature(oPC, 100);
    TakeGoldFromCreature(30, oPC, 1);
    SetGlobalNumber("AFTER", GetGold(oPC));
    CreateItemOnObject("gem", oPC, 4);
    GiveXPToCreature(oPC, 50);
}"#;
    let routines = Routines::parse(GAME).map_err(|why| why.to_string())?;
    let name = "group_script";
    let ncs = script_ncs::compile::compile(name, SCRIPT.as_bytes(), &|_| None, &routines);
    let scripts = [(name, ncs.map_err(|why| why.to_string())?)];
    let config = WorldConfig {
        seats: SEATS,
        ..WorldConfig::one_seat()
    };
    let with_bag = |level: Level| {
        let Some(module) = level.module() else {
            return level;
        };
        let mut data = (**module).clone();
        let at = data.entry.position;
        let bag = container("bag", [at[0], at[1] + 1.0, at[2]], &["coins"]);
        data.placements.push(Placement::Own(bag));
        level.with_module(data)
    };
    let mut index = 0;
    let made = Game::asking(config, SessionRules::default(), |level| {
        let level = with_bag(level).with_scripts(library(GAME, scripts).with_items(catalog()));
        let count = level.module().map_or(0, |module| module.placements.len());
        index = count.saturating_sub(1) as u32;
        level
    });
    let mut game = begin(made?)?;
    joins(&mut game, 0, REDS);
    let begin = all(&game);
    change(&mut game, |state| {
        let pending = Pending::new(name, ObjectId(0));
        state.pending.push_back(pending);
    });
    game.steps(2);
    let numbers = &game.world.script_state().numbers;
    let numbers = ["BEFORE", "AFTER"].map(|name| crate::script::global(numbers, name).copied());
    let scripted = all(&game);

    for action in [Action::Open(index), Action::TakeAll(index)] {
        game.step([(0, action)]);
    }
    game.steps(1);
    let looted = all(&game);

    let deck = [Card::parse("+1").ok_or("no card")?; 10];
    let player = game.players[0].0;
    change(&mut game, |state| {
        let gold = state.gold_of(state.payer(player));
        let table = Match::new(deck, Vec::new(), (50, gold), false, (String::new(), 0));
        state.pazaak.push(Match { player, ..table });
    });
    game.step([(0, Action::Pazaak(Move::Wager(20)))]);
    let bet = all(&game);

    let party: Has = (1_000, 3, (10, 4), 1_000);
    // What a script of the story gives as experience goes to each group once.
    let own = |credits, gems, xp| -> Vec<Has> {
        let first = (credits, gems, (0, 0), xp);
        let party = (party.0, party.1, party.2, xp);
        vec![first, party, party, party]
    };
    check(
        begin == own(0, 0, 1_000)
            && numbers == [Some(0), Some(70)]
            && scripted == own(70, 4, 1_050)
            && looted == own(71, 4, 1_050)
            && bet == own(51, 4, 1_050),
        format!(
            "at first {begin:?}. The script read {numbers:?}, and then the players have {scripted:?}. After the container {looted:?}, and after a bet of 20 credits {bet:?}"
        ),
    )
}

/// Everything belongs to the world. Groups change nothing about it, and mods find the purse and
/// the items of the world.
fn world() -> Result<String, String> {
    let mut game = game(rules_of(Belonging::World))?;
    let before = all(&game);
    joins(&mut game, 1, REDS);
    joins(&mut game, 0, BLUES);
    pays(&mut game, Owner::World, 50);
    let second = game.players[1];
    pays(&mut game, Owner::Holder(second), 5);
    game.reload()?;
    game.steps(2);
    let after = all(&game);
    let state = game.world.script_state();
    let named = [Owner::World, Owner::Group(0), Owner::Group(REDS)];
    let named = named.map(|owner| state.money(PurseId::credits_of(owner)));
    let has: Has = (1_000, 3, (10, 4), 1_000);
    check(
        before == [has; 4]
            && after == [(1_055, 3, (10, 4), 1_000); 4]
            && is_shown(&game)
            && named == [1_055, 1_055, 0],
        format!(
            "everybody has {before:?}, and {after:?} after two gifts. The world, the party and a group have {named:?} credits"
        ),
    )
}

/// The project changes its rule while two of the players are in a group. Nothing is lost or
/// doubled on the way from any rule to any other one.
fn other_rules() -> Result<String, String> {
    use Belonging::{Character, Group, World};
    let mut lines = Vec::new();
    let mut is_right = true;
    for from in [Group, Character, World] {
        for to in [Group, Character, World] {
            if from == to {
                continue;
            }
            let mut game = game(rules_of(from))?;
            for player in [1, 2] {
                joins(&mut game, player, REDS);
            }
            // The second player gets some of everything, for whoever it belongs to.
            let who = game.players[1].0;
            let pack = game.world.script_state().pack_of(who);
            change(&mut game, |state| {
                state.add_gold(state.payer(who), 300);
                let stock = match pack {
                    PARTY => &mut state.components,
                    _ => &mut state.hoards.entry(pack).or_default().0,
                };
                *stock += 5;
            });
            game.give(pack, "gem", 2, false)?;
            game.steps(1);
            let before = total(&game);
            let desk = Arc::clone(&game.desk);
            let rules = rules_of(to);
            let mods = Profile(Arc::new(move || asking(&desk, rules)));
            game.level = game.level.clone().with_mods(Some(Arc::new(mods)));
            game.reload()?;
            game.steps(2);
            let credits: Vec<i32> = all(&game).iter().map(|has| has.0).collect();
            // From the world everything goes to the group of the first player, or to the first
            // player.
            let wanted = match (from, to) {
                (_, World) => [1_300; 4],
                (World, Group) => [1_300, 0, 0, 1_300],
                (World, Character) => [1_300, 0, 0, 0],
                (_, Group) => [1_000, 300, 300, 1_000],
                (_, Character) => [1_000, 300, 0, 0],
            };
            let own = game.world.script_state().mods.own;
            is_right &= credits == wanted
                && total(&game) == before
                && before[0] == 1_300
                && is_shown(&game)
                && own == Shares::of(&rules);
            lines.push(format!("{from:?} to {to:?}: {credits:?}"));
        }
    }
    check(is_right, lines.join(". "))
}

/// A save from before groups had things of their own. The things of the party go to the group
/// of the first player.
fn older_save() -> Result<String, String> {
    let mut lines = Vec::new();
    let mut is_right = true;
    for (first, wanted) in [
        (0, [1_000, 0, 1_000, 1_000]),
        (REDS, [1_000, 1_000, 0, 0]),
        (BLUES, [1_000, 0, 0, 0]),
    ] {
        let mut game = game(SessionRules::default())?;
        let [me, other] = [game.players[0].0, game.players[1].0];
        change(&mut game, |state| {
            let groups = BTreeMap::from([(me, first), (other, REDS)]);
            let ledger = Arc::make_mut(&mut state.mods.factions);
            ledger.groups = groups;
            ledger.groups.retain(|_, group| *group != 0);
        });
        let before = total(&game);
        let is_older = !game.world.script_state().mods.apart;
        game.reload()?;
        game.steps(2);
        let has = all(&game);
        let credits: Vec<i32> = has.iter().map(|has| has.0).collect();
        let gems: Vec<u32> = has.iter().map(|has| has.1).collect();
        // Nobody loses the experience that everybody had until now.
        is_right &= is_older
            && credits == wanted
            && gems == wanted.map(|credits| if credits > 0 { 3 } else { 0 })
            && has.iter().all(|has| has.3 == 1_000)
            && is_shown(&game)
            && total(&game) == before;
        lines.push(format!(
            "the first player in the group {first}: {credits:?} credits and {gems:?} gems"
        ));
    }
    check(is_right, lines.join(". "))
}

/// The highest number of a group works, and a higher one is refused. Money for a group without
/// players waits for the first one who joins it. When the campaign has the most purses, a new group
/// gets no money, but one that has a purse does.
fn made_up() -> Result<String, String> {
    let mut game = game(SessionRules::default())?;
    let refused = joins(&mut game, 1, LAST_GROUP + 1);
    let split = game.world.script_state().mods.apart;
    let taken = joins(&mut game, 1, LAST_GROUP);
    pays(&mut game, Owner::Group(BLUES), 80);
    game.give(group_holder(BLUES), "gem", 1, false)?;
    let waiting = all(&game);
    joins(&mut game, 2, BLUES);
    let joined = all(&game);
    change(&mut game, |state| {
        for nth in 1..=MOST_PURSES as u32 {
            state.add_money(PurseId::credits_of(Owner::Group(1_000 + nth)), 5);
        }
    });
    let paid = [500, 1_001].map(|group| {
        pays(&mut game, Owner::Group(group), 80);
        game.money(Owner::Group(group))
    });
    let party: Has = (1_000, 3, (10, 4), 1_000);
    let alone: Has = (0, 0, (0, 0), 1_000);
    check(
        refused == refusals::GROUP
            && !split
            && taken.is_empty()
            && waiting == [party, alone, party, party]
            && joined == [party, alone, (80, 1, (0, 0), 1_000), party]
            && paid == [0, 85],
        format!(
            "a number that is too high is refused with \"{refused}\". The players had {waiting:?}, and {joined:?} after one joined a group with 80 credits. With the most purses, a new group and an old one have {paid:?} credits after both got 80"
        ),
    )
}
