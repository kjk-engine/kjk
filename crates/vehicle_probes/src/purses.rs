//! Checks of the money of characters who go from one universe of a server to another, and of the
//! things of their groups.

use std::collections::BTreeMap;
use std::sync::Arc;

use sim::handoff::{Handoff, HandoffRefused};
use sim::hooks::{Hooks, ModHooks};
use sim::inventory::{Item, PARTY};
use sim::probe::Checks;
use sim::script::mods::group_holder;
use sim::{
    Beginning, CampaignIntent, Command, Level, RuleBook, Seat, StepReason, TickInput, Universe,
    UniverseHead, UniverseLoadPolicy, WorldConfig,
};
use sim_core::campaign::{Belonging, ModRequest, Owner, PurseId, Request, SessionRules, credits};
use sim_core::faction::FactionRequest;
use sim_core::universe::CellFrame;
use sim_core::{IdShare, InternId, SimId, UniverseId};

use crate::orders::Notes;
use crate::travel::{GUEST, PILOT, Trip};
use crate::{CELL, Drive, TICK_MS};

/// The seat that the player gets in the second universe.
const THERE: Seat = Seat(3);

/// The rule of a project about whom credits belong to. Its mod has the number 0.
struct CreditsOf(Belonging);

impl ModHooks for CreditsOf {
    fn hooks(&self) -> Hooks {
        Hooks {
            session: SessionRules {
                credits: self.0,
                ..SessionRules::default()
            },
            mod_ids: [(0, "groups".to_string())].into(),
            ..Hooks::default()
        }
    }

    fn digest(&self) -> [u8; 32] {
        [0x50; 32]
    }
}

/// Another currency than credits.
fn favours(owner: Owner) -> PurseId {
    PurseId {
        owner,
        currency: InternId::of("favours"),
    }
}

fn change(universe: &mut Universe, purse: PurseId, amount: i64) -> Result<(), String> {
    let add = |state: &mut sim::script::State| state.add_money(purse, amount);
    let added = universe.with_cell_script_state_mut(CELL, add);
    (added == Some(amount))
        .then_some(())
        .ok_or_else(|| format!("{added:?} instead of {amount} was added"))
}

/// The credits of a character, and what else belongs to them.
fn money(universe: &Universe, who: SimId) -> Option<(i64, i64)> {
    let state = universe.cell_script_state(CELL)?;
    let own = Owner::Holder(who);
    let credits = state.money(PurseId::credits_of(own));
    Some((credits, state.money(favours(own))))
}

fn steps(universe: &mut Universe, tick: &mut u64, seats: &[Seat], count: u32) {
    for _ in 0..count {
        *tick += 1;
        let mut input = TickInput::default();
        for seat in seats {
            input.insert(*seat, Command::default());
        }
        universe.step(*tick, &input, TICK_MS, StepReason::Authority);
    }
}

fn arrive(universe: &mut Universe, handoff: &Handoff, seat: Seat) -> Result<(), String> {
    // As it is written to a disk or sent to another process.
    let handoff = Handoff::decode(&handoff.encode()).map_err(|why| why.to_string())?;
    let mut arrival = handoff.left.clone();
    let old: Vec<Seat> = handoff.seats().collect();
    arrival.seats = old.into_iter().map(|old| (old, seat)).collect();
    let done = universe.take_in(&handoff, &arrival, |_| unreachable!());
    done.map(drop).map_err(|why| why.to_string())
}

/// Two universes of a server. Both players are in the first one.
struct Pair {
    here: Universe,
    there: Universe,
    level: Level,
    /// The one who goes, and the other one.
    who: SimId,
    other: SimId,
    tick: u64,
}

fn text(why: HandoffRefused) -> String {
    why.to_string()
}

impl Pair {
    fn new(credits: Belonging) -> Result<Self, String> {
        let share = |nth| IdShare { nth, of: 2 };
        // Whom things belong to is a rule for areas with scripts.
        let level: Level = Trip::area("field", crate::ground())?
            .with_module(crate::empty_module()?)
            .with_scripts(sim::probe::library_of([], sim::inventory::Catalog::new([])))
            .with_mods(Some(Arc::new(CreditsOf(credits))));
        let mut drive = Drive::among_cells(3, level.clone(), CellFrame::root(CELL), 2)?;
        drive.universe.join_server(share(0)).map_err(text)?;
        drive.run(Command::default(), 0.5);
        let (who, tick, mut here) = (drive.player, drive.tick, drive.universe);
        let snapshot = here.cell_mut(CELL).ok_or("no cell")?.snapshot();
        let other = snapshot.body(GUEST).ok_or("the other one is gone")?.id;
        let clock = here.campaign().clock;
        let there = Universe::of_server(Beginning {
            share: share(1),
            clock: (clock.tick, clock.time_ms),
            max_active_cells: 3,
            seats: 4,
            root: CellFrame::root(CELL),
            level: level.clone(),
            config: WorldConfig::one_seat(),
            rules: Arc::new(RuleBook::defaults()),
        })?;
        Ok(Self {
            here,
            there,
            level,
            who,
            other,
            tick,
        })
    }

    /// Two ticks in both universes, with the players of these seats.
    fn steps(&mut self, here: &[Seat], there: &[Seat]) {
        let time_ms = self.here.campaign().clock.time_ms;
        let time_ms = time_ms.max(self.there.campaign().clock.time_ms);
        for (universe, seats) in [(&mut self.here, here), (&mut self.there, there)] {
            universe.catch_up(self.tick, time_ms);
            steps(universe, &mut self.tick.clone(), seats, 2);
        }
        self.tick += 2;
    }

    /// A mod puts the player into the group.
    fn joins(&mut self, who: SimId, group: u32) -> Result<(), String> {
        let request = ModRequest {
            mod_index: 0,
            cell: CELL,
            request: Request::Faction(FactionRequest::Group { who, group }),
        };
        let intent = CampaignIntent::ModRequest(request);
        if !self.here.queue_cell_intent(CELL, intent) {
            return Err("there is no cell for the request".to_string());
        }
        self.here.flush_pending_intents();
        let state = self.here.cell_script_state(CELL).ok_or("no cell")?;
        match state.pack_of(who.0) == group_holder(group) {
            true => Ok(()),
            false => Err(format!("{} is not in group {group}", who.0)),
        }
    }

    /// The first universe as it was at the time of this save.
    fn load(&self, save: &[u8]) -> Result<Universe, String> {
        let head = UniverseHead::decode(save).map_err(|why| why.to_string())?;
        let level = |_| self.level.clone();
        let loaded = Universe::from_head(&head, level, UniverseLoadPolicy::default());
        Ok(loaded.map_err(|why| why.to_string())?.universe)
    }
}

/// What a group has: credits, favours, gems and components.
type Things = [i64; 4];

/// The template of the items in these checks.
const GEM: &str = "gem";
const FIRST_GEM: u32 = 70_000_000;

/// A group gets these things. The numbers of its items follow `first`.
fn endow(universe: &mut Universe, group: u32, things: Things, first: u32) {
    let [gold, favour, gems, components] = things;
    let holder = group_holder(group);
    universe.change_kept(|campaign| {
        let scripts = &mut campaign.scripts;
        match holder {
            PARTY => {
                scripts.gold += gold as i32;
                scripts.components += components as i32;
            }
            _ => {
                let purse = PurseId::credits_of(Owner::Group(group));
                scripts.mods.add(purse, gold);
                scripts.hoards.entry(holder).or_default().0 += components as i32;
            }
        }
        // When credits belong to everybody, the purse of the party has the name of the world.
        let owner = match (group, scripts.mods.own.credits) {
            (0, Belonging::World) => Owner::World,
            _ => Owner::Group(group),
        };
        scripts.mods.add(favours(owner), favour);
        for id in (first..).take(gems as usize) {
            let gem = Item {
                template: GEM.to_string(),
                holder,
                slot: None,
                stack: 1,
                charges: 0,
                droppable: true,
                plot: false,
                identified: true,
                infinite: false,
                non_equippable: false,
                upgrades: 0,
                fitted: Vec::new(),
            };
            scripts.items.insert(id, gem);
        }
    });
}

/// What the player `who` can use.
fn things(universe: &Universe, who: SimId) -> Things {
    let Some(state) = universe.cell_script_state(CELL) else {
        return [-1; 4];
    };
    let (payer, pack) = (state.payer(who.0), state.pack_of(who.0));
    let group = state.mods.factions.groups.get(&who.0).copied();
    let group = group.filter(|_| state.mods.apart).unwrap_or(0);
    let components = match pack {
        PARTY => state.components,
        _ => state.hoards.get(&pack).map_or(0, |hoard| hoard.0),
    };
    [
        i64::from(state.gold_of(payer)),
        state.money(favours(Owner::Group(group))),
        state.items.held_by(pack).count() as i64,
        i64::from(components),
    ]
}

/// Everything that anybody in the universe has.
fn total(universe: &Universe) -> Things {
    let scripts = &universe.campaign().scripts;
    let money = |is_credits: bool| -> i64 {
        let purses = scripts.mods.money.iter();
        let purses = purses.filter(|(purse, _)| (purse.currency == credits()) == is_credits);
        purses.map(|(_, amount)| amount).sum()
    };
    let hoards = scripts.hoards.values().map(|(components, _)| *components);
    [
        i64::from(scripts.gold) + money(true),
        money(false),
        scripts.items.values().count() as i64,
        i64::from(scripts.components + hoards.sum::<i32>()),
    ]
}

fn sum(all: &[Things]) -> Things {
    std::array::from_fn(|at| all.iter().map(|one| one[at]).sum())
}

const REDS: u32 = 5;
const BLUES: u32 = 6;
const NOTHING: Things = [0; 4];

/// One case of [`with_a_group`].
struct Case {
    name: &'static str,
    credits: Belonging,
    /// The groups of the player who goes first and of the other one.
    groups: [u32; 2],
    /// What the other one has after the first one went.
    here: Things,
    /// What the first one has in the other universe.
    there: Things,
    /// What is still in the first universe when both are gone.
    left: Things,
    /// What the two have in the other universe at the end.
    both: [Things; 2],
}

/// Two players go to another universe one after the other. The things of a group go along with the
/// last one of the group who leaves. While another one of the group is there, they stay, and the
/// things of everybody always stay. Nothing is lost or doubled.
fn with_a_group() -> Result<String, String> {
    let mut notes = Notes::default();
    let (own, party): (Things, Things) = ([500, 7, 2, 6], [200, 1, 1, 3]);
    let cases = [
        Case {
            name: "the last one of a group",
            credits: Belonging::Group,
            groups: [REDS, 0],
            here: party,
            there: own,
            left: NOTHING,
            both: [own, party],
        },
        Case {
            name: "another one stays",
            credits: Belonging::Group,
            groups: [REDS, REDS],
            here: own,
            there: NOTHING,
            // Nobody is in the party any more, so its things wait there.
            left: party,
            both: [own, own],
        },
        Case {
            name: "both in the party",
            credits: Belonging::Group,
            groups: [0, 0],
            here: party,
            there: NOTHING,
            left: NOTHING,
            both: [party, party],
        },
        // The items still belong to the groups.
        Case {
            name: "credits of everybody",
            credits: Belonging::World,
            groups: [REDS, 0],
            here: party,
            there: [0, 0, 2, 6],
            left: [200, 1, 0, 0],
            both: [[0, 0, 2, 6], [0, 0, 1, 3]],
        },
    ];
    for case in cases {
        let mut pair = Pair::new(case.credits)?;
        let (who, other) = (pair.who, pair.other);
        for (player, group) in [who, other].into_iter().zip(case.groups) {
            if group != 0 {
                pair.joins(player, group)?;
            }
        }
        endow(&mut pair.here, 0, party, FIRST_GEM);
        if case.groups[0] != 0 {
            let own = match case.credits {
                Belonging::World => [0, 0, own[2], own[3]],
                _ => own,
            };
            endow(&mut pair.here, REDS, own, FIRST_GEM + 100);
        }
        pair.here.change_kept(|campaign| {
            let xp = &mut campaign.scripts.xp;
            xp.insert(group_holder(case.groups[0]), 900);
        });
        pair.steps(&[PILOT, GUEST], &[]);
        let all = total(&pair.here);
        let mut same = |what: &str, found: Things, wanted: Things| {
            notes.same(&format!("{}, {what}", case.name), found, wanted);
        };

        let handoff = pair.here.hand_off(who, 1).map_err(text)?;
        pair.steps(&[GUEST], &[]);
        same("here", things(&pair.here, other), case.here);
        arrive(&mut pair.there, &handoff, THERE)?;
        pair.steps(&[GUEST], &[THERE]);
        same("there", things(&pair.there, who), case.there);
        let state = pair.there.cell_script_state(CELL).ok_or("no cell")?;
        let xp = i64::from(state.xp(state.learner(who.0)));
        same("experience", [xp, 0, 0, 0], [900, 0, 0, 0]);
        let now = sum(&[total(&pair.here), total(&pair.there)]);
        same("together", now, all);

        let handoff = pair.here.hand_off(other, 1).map_err(text)?;
        same("left", total(&pair.here), case.left);
        // Nobody arrives in the tick in which they left.
        pair.steps(&[], &[THERE]);
        arrive(&mut pair.there, &handoff, Seat(2))?;
        pair.steps(&[], &[THERE, Seat(2)]);
        let [first, second] = [who, other].map(|who| things(&pair.there, who));
        same("the first one at the end", first, case.both[0]);
        same("the other one at the end", second, case.both[1]);
        let now = sum(&[total(&pair.here), total(&pair.there)]);
        same("together at the end", now, all);
    }
    notes.end("the things of a group went along with its last player")
}

/// The first universe stops after a player went, and starts again from a save from before that.
/// What went along is gone from it, also when the player was in another group at the time of the
/// save.
fn after_an_older_save() -> Result<String, String> {
    let mut notes = Notes::default();
    let (own, party): (Things, Things) = ([500, 7, 2, 6], [200, 1, 1, 3]);
    // What the group gets after the save.
    let more: Things = [40, 0, 1, 0];
    // The groups of the two players at the time of the save, the group in which the player goes,
    // what the other one has afterwards, and what everybody has together.
    let cases = [
        ("the same group", [REDS, 0], REDS, party, party),
        ("another group", [REDS, 0], BLUES, party, party),
        (
            "another one stays",
            [REDS; 2],
            REDS,
            own,
            sum(&[own, party]),
        ),
        // The 40 credits are taken from the group in which the player was, because nobody knows
        // where they came from.
        ("a new group", [0, 0], BLUES, [160, 1, 1, 3], [160, 1, 1, 3]),
    ];
    for (name, groups, goes_in, left, all) in cases {
        let mut pair = Pair::new(Belonging::Group)?;
        let (who, other) = (pair.who, pair.other);
        for (player, group) in [who, other].into_iter().zip(groups) {
            if group != 0 {
                pair.joins(player, group)?;
            }
        }
        endow(&mut pair.here, 0, party, FIRST_GEM);
        if groups[0] != 0 {
            endow(&mut pair.here, REDS, own, FIRST_GEM + 100);
        }
        pair.steps(&[PILOT, GUEST], &[]);
        let save = pair.here.to_head().encode();
        if goes_in != groups[0] {
            pair.joins(who, goes_in)?;
        }
        endow(&mut pair.here, goes_in, more, FIRST_GEM + 200);
        let handoff = pair.here.hand_off(who, 1).map_err(text)?;
        let mut loaded = pair.load(&save)?;
        let level = pair.level.clone();
        loaded.forget_handed_off(&handoff, |_| level.clone())?;
        notes.same(name, things(&loaded, other), left);
        notes.same(&format!("{name}, together"), total(&loaded), all);
    }
    notes.end("a universe forgets what went along after its last save")
}

/// A player goes to another universe with their money and comes back. Meanwhile somebody pays
/// them in the first universe.
fn there_and_back() -> Result<String, String> {
    let Pair {
        here: mut first,
        mut there,
        who,
        other,
        mut tick,
        ..
    } = Pair::new(Belonging::Character)?;
    let here = &mut first;

    let mut notes = Notes::default();
    let begins = [who, other].map(|who| money(here, who));
    notes.same("money at first", begins, [Some((0, 0)); 2]);
    change(here, PurseId::credits_of(Owner::Holder(who)), 500)?;
    change(here, favours(Owner::Holder(who)), 7)?;
    change(here, PurseId::credits_of(Owner::Holder(other)), 200)?;
    steps(here, &mut tick, &[PILOT, GUEST], 2);

    let handoff = here.hand_off(who, 1).map_err(text)?;
    steps(here, &mut tick, &[GUEST], 2);
    let left = [who, other].map(|who| money(here, who));
    notes.same("who is left", left, [Some((0, 0)), Some((200, 0))]);
    let players = |universe: &Universe| -> BTreeMap<u8, u32> {
        let players = &universe.campaign().scripts.mods.players;
        players.iter().map(|(seat, of)| (*seat, of.own)).collect()
    };
    let only_other = BTreeMap::from([(GUEST.0, other.0)]);
    notes.same("whose purses are left", players(here), only_other);

    // Somebody pays the player, who is not here.
    let waiting = Owner::Character(UniverseId::of(who));
    change(here, PurseId::credits_of(waiting), 40)?;
    steps(here, &mut tick, &[GUEST], 2);

    let (clock, mut there_tick) = (there.campaign().clock, tick);
    there.catch_up(tick, clock.time_ms.max(here.campaign().clock.time_ms));
    steps(&mut there, &mut there_tick, &[], 1);
    arrive(&mut there, &handoff, THERE)?;
    steps(&mut there, &mut there_tick, &[THERE], 2);
    notes.same("the money there", money(&there, who), Some((500, 7)));
    let only_who = BTreeMap::from([(THERE.0, who.0)]);
    notes.same("whose purse it is there", players(&there), only_who);
    change(&mut there, PurseId::credits_of(Owner::Holder(who)), -100)?;
    steps(&mut there, &mut there_tick, &[THERE], 2);

    let handoff = there.hand_off(who, 0).map_err(text)?;
    let time_ms = there.campaign().clock.time_ms;
    here.catch_up(there_tick, time_ms);
    tick = there_tick;
    steps(here, &mut tick, &[GUEST], 1);
    let state = here.cell_script_state(CELL).ok_or("no cell")?;
    let still = state.money(PurseId::credits_of(waiting));
    notes.same("what waits for the player", still, 40);
    arrive(here, &handoff, PILOT)?;
    steps(here, &mut tick, &[PILOT, GUEST], 2);
    notes.same("the money at home", money(here, who), Some((440, 7)));
    notes.same("the other one", money(here, other), Some((200, 0)));
    let waits = here.campaign().scripts.mods.waiting().count();
    notes.same("nothing waits any more", waits, 0);
    notes.end("500 credits went along, 100 were spent there, and 40 waited at home")
}

pub fn probes() -> Checks {
    vec![
        ("a player's money goes along", there_and_back()),
        (
            "the things of a group go along with its last player",
            with_a_group(),
        ),
        (
            "a universe forgets the things of a group that went",
            after_an_older_save(),
        ),
    ]
}
