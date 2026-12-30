//! Checks of the money of characters who go from one universe of a server to another.

use std::collections::BTreeMap;
use std::sync::Arc;

use sim::handoff::{Handoff, HandoffRefused};
use sim::hooks::{Hooks, ModHooks};
use sim::probe::Checks;
use sim::{
    Beginning, Command, Level, RuleBook, Seat, StepReason, TickInput, Universe, WorldConfig,
};
use sim_core::campaign::{Belonging, Owner, PurseId, SessionRules};
use sim_core::universe::CellFrame;
use sim_core::{IdShare, InternId, SimId, UniverseId};

use crate::orders::Notes;
use crate::travel::{GUEST, PILOT, Trip};
use crate::{CELL, Drive, TICK_MS};

/// The seat that the player gets in the second universe.
const THERE: Seat = Seat(3);

/// The rule of a project that every player has credits of their own.
struct OwnCredits;

impl ModHooks for OwnCredits {
    fn hooks(&self) -> Hooks {
        Hooks {
            session: SessionRules {
                credits: Belonging::Character,
                ..SessionRules::default()
            },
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

/// A player goes to another universe with their money and comes back. Meanwhile somebody pays
/// them in the first universe.
fn there_and_back() -> Result<String, String> {
    let text = |why: HandoffRefused| why.to_string();
    let share = |nth| IdShare { nth, of: 2 };
    // Whom credits belong to is a rule for areas with scripts.
    let area: Level = Trip::area("field", crate::ground())?
        .with_module(crate::empty_module()?)
        .with_scripts(sim::probe::library_of([], sim::inventory::Catalog::new([])))
        .with_mods(Some(Arc::new(OwnCredits)));
    let mut drive = Drive::among_cells(3, area.clone(), CellFrame::root(CELL), 2)?;
    drive.universe.join_server(share(0)).map_err(text)?;
    drive.run(Command::default(), 0.5);
    let (who, mut tick) = (drive.player, drive.tick);
    let here = &mut drive.universe;
    let snapshot = here.cell_mut(CELL).ok_or("no cell")?.snapshot();
    let other = snapshot.body(GUEST).ok_or("the other one is gone")?.id;
    let clock = here.campaign().clock;
    let mut there = Universe::of_server(Beginning {
        share: share(1),
        clock: (clock.tick, clock.time_ms),
        max_active_cells: 3,
        seats: 4,
        root: CellFrame::root(CELL),
        level: area,
        config: WorldConfig::one_seat(),
        rules: Arc::new(RuleBook::defaults()),
    })?;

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
    vec![("a player's money goes along", there_and_back())]
}
