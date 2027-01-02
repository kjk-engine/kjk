//! What the cells of a universe share: whatever happens in several of them in
//! one tick must end as it would in one world.

use std::sync::Arc;

use sim::fog::{Explored, of};
use sim::hooks::{ComponentLifetime, ComponentPlaces};
use sim::inventory::{Item, PARTY};
use sim::rng::SimRng;
use sim::script::State;
use sim::{
    CampaignIntent, CellId, Level, Seat, Snapshot, Stash, Stashed, StepReason, TickInput, Universe,
    UniverseHead, UniverseLoadPolicy,
};

use crate::{
    A, B, C, Declares, arenas, avatar, edit, library, load, rows, save, snapshot, step, universe,
    write_row,
};

/// One thing that scripts and players do to the campaign.
#[derive(Debug, Clone)]
enum Deed {
    Gold(i32),
    Chemicals(i32),
    Xp(u32, i32),
    Quest(u32, i32),
    Global(u32, i32),
    Read(u32),
    Gain(u32, u16),
    Use(u32),
}

impl Deed {
    fn pick(rng: &mut SimRng, state: &State, minted: u32) -> Deed {
        let few = |rng: &mut SimRng| rng.below(4);
        let amount = |rng: &mut SimRng| rng.below(41) as i32 - 15;
        match rng.below(8) {
            0 => Deed::Gold(amount(rng)),
            1 => Deed::Chemicals(amount(rng)),
            2 => Deed::Xp(few(rng), amount(rng)),
            3 => Deed::Quest(few(rng), amount(rng)),
            4 => Deed::Global(few(rng), amount(rng)),
            5 => Deed::Read(rng.below(40)),
            6 => Deed::Gain(minted, 1 + few(rng) as u16),
            _ => {
                let held: Vec<u32> = state.items.held_ids(PARTY).collect();
                let at = rng.below(held.len().max(1) as u32) as usize;
                held.get(at).map_or(Deed::Gold(1), |item| Deed::Use(*item))
            }
        }
    }

    fn happen(&self, state: &mut State) {
        let add = |amount: &mut i32, by: i32| *amount = (*amount + by).max(0);
        match *self {
            Deed::Gold(by) => add(&mut state.gold, by),
            Deed::Chemicals(by) => add(&mut state.chemicals, by),
            Deed::Xp(who, by) => add(state.xp.entry(who).or_insert(0), by),
            Deed::Quest(quest, stage) => {
                state.set_quest(&format!("quest_{quest}"), stage, true);
            }
            Deed::Global(global, value) => {
                state.numbers.insert(format!("k_global_{global}"), value);
            }
            Deed::Read(datapad) => {
                state.seen_templates.insert(format!("datapad_{datapad}"));
            }
            Deed::Gain(id, stack) => {
                state.items.insert(id, held_by_party(stack));
            }
            Deed::Use(id) => match state.items.get(&id).map(|item| item.stack) {
                Some(0 | 1) => {
                    state.items.remove(&id);
                }
                Some(_) => {
                    state.items.get_mut(&id).expect("it is there").stack -= 1;
                }
                None => {}
            },
        }
    }
}

fn held_by_party(stack: u16) -> Item {
    crate::item("g_i_medeqpmnt01", PARTY, stack)
}

/// The parts of the campaign that a `Deed` can change.
fn ledger(state: &State) -> String {
    let State {
        gold,
        chemicals,
        xp,
        journal,
        numbers,
        seen_templates,
        items,
        ..
    } = state;
    let items: Vec<_> = items.iter().collect();
    format!("{gold} {chemicals} {xp:?} {journal:?} {numbers:?} {seen_templates:?} {items:?}")
}

/// Does up to three deeds in every cell of each of `universes`, and the same
/// deeds one after another in `one_world`. A deed that changes nothing in its
/// own cell, such as a global set to the value it has, does not count.
fn deeds(rng: &mut SimRng, universes: &mut [&mut Universe], one_world: &mut State) {
    for cell in universes[0].active_cell_ids() {
        for _ in 0..rng.below(4) {
            let state = universes[0].cell_script_state(cell).expect("active cell");
            let deed = Deed::pick(rng, state, state.next_item.peek());
            let before = ledger(state);
            for universe in universes.iter_mut() {
                universe.with_cell_script_state_mut(cell, |state| {
                    deed.happen(state);
                    if let Deed::Gain(id, _) = deed {
                        assert_eq!(state.next_item.take(), Some(id));
                    }
                });
            }
            let state = universes[0].cell_script_state(cell).expect("active cell");
            if ledger(state) != before {
                deed.happen(one_world);
            }
        }
    }
}

/// Random deeds in two or three cells end as they do in one world, whichever
/// cell steps first, in every cell, and also after a save and a load. The party
/// always has enough of everything (`trades` has the other case).
#[test]
fn deeds_in_several_cells_end_as_in_one_world() {
    for (seed, ids) in (0..12).flat_map(|seed| [(seed, vec![A, B]), (seed, vec![A, B, C])]) {
        let start = || {
            let mut universe = universe(&arenas(&ids), 1);
            universe.with_cell_script_state_mut(A, |state| {
                (state.gold, state.chemicals) = (5_000, 5_000);
                state.xp.extend((0..4).map(|who| (who, 5_000)));
            });
            step(&mut universe, 1);
            universe
        };
        let (mut forward, mut backward) = (start(), start());
        let mut one_world = forward.cell_script_state(A).expect("cell").clone();
        let rng = &mut SimRng::new(seed, 7);
        let mut agree = |ticks: std::ops::Range<u64>, one: &mut Universe, other: &mut Universe| {
            for tick in ticks {
                deeds(rng, &mut [one, other], &mut one_world);
                let input = TickInput::default();
                let hashes = [(&mut *one, false), (&mut *other, true)].map(|(u, reversed)| {
                    let step = u.step_with_order(tick, &input, 8, StepReason::Authority, reversed);
                    step.universe_hash()
                });
                assert_eq!(hashes[0], hashes[1], "seed {seed}, {ids:?}, tick {tick}");
                for cell in &ids {
                    let state = one.cell_script_state(*cell).expect("cell");
                    assert_eq!(
                        ledger(state),
                        ledger(&one_world),
                        "seed {seed}, {ids:?}, tick {tick}, cell {cell:?}"
                    );
                }
            }
        };
        agree(2..60, &mut forward, &mut backward);

        let saved = forward.encode_multi_cell_head().expect("several cells");
        let head = UniverseHead::decode(&saved).expect("it reads back");
        let policy = UniverseLoadPolicy::default();
        let mut loaded = Universe::from_head(&head, |_| Level::arena(), policy)
            .expect("it loads")
            .universe;
        agree(60..90, &mut forward, &mut loaded);
    }
}

/// A cell that was put away and comes back has what the party gained since, and
/// shows it to the player who goes there.
#[test]
fn a_cell_that_returns_has_the_campaign_of_now() {
    let level = approved_tests::proving_ground().with_scripts(library());
    let mut universe = universe(&[(A, level.clone()), (B, level.clone())], 2);
    step(&mut universe, 1);
    universe.demote_cell(B).expect("nobody is in it");
    assert!(universe.queue_cell_intent(A, CampaignIntent::GoldDelta(75)));
    universe.with_cell_script_state_mut(A, |state| {
        let id = state.next_item.take().expect("cell A has item ids left");
        state.items.insert(id, held_by_party(2));
    });
    step(&mut universe, 2);
    let config = sim::WorldConfig::one_seat();
    (universe.activate_cell(B, crate::frame(B, 1), level, config)).expect("it returns");
    let ledgers = [A, B].map(|cell| ledger(universe.cell_script_state(cell).expect("cell")));
    assert!(ledgers[0].starts_with("75 "));
    assert_eq!(ledgers[0], ledgers[1]);
    let guest = avatar(&mut universe, Seat(1));
    assert!(universe.rehome_entity(guest, A, B));
    step(&mut universe, 3);
    let gold = [A, B].map(|cell| snapshot(&mut universe, cell).goods.gold);
    assert_eq!(gold, [75, 75], "what the screens show");
}

/// A row of a component that lasts the game is in every cell, any other only
/// where its character is. A row that is taken away is gone everywhere.
#[test]
fn component_writes_go_where_the_row_belongs() {
    let lasting = [
        ("game_wide", ComponentLifetime::Game),
        ("on_body", ComponentLifetime::Entity),
    ];
    let level = Declares(
        lasting
            .map(|(name, lasts)| (name, lasts, ComponentPlaces::NONE))
            .into(),
    )
    .in_level(Level::arena());
    let mut universe = universe(&[(A, level.clone()), (B, level)], 1);
    step(&mut universe, 1);
    let body = avatar(&mut universe, Seat(0));
    for (tick, bytes) in [(2, Some(vec![1, 2, 3, 4])), (3, None)] {
        for component in ["game_wide", "on_body"] {
            // Asked for in the cell where the character is not.
            write_row(&mut universe, B, component, body, bytes.clone());
        }
        step(&mut universe, tick);
        let row = bytes.map(|bytes| vec![(body, bytes)]);
        for (cell, component, expected) in [
            (A, "game_wide", row.clone()),
            (B, "game_wide", row.clone()),
            (A, "on_body", row),
            (B, "on_body", None),
        ] {
            let there = rows(&mut universe, cell, component);
            assert_eq!(there, expected, "{component} in {cell:?} at tick {tick}");
        }
    }
}

/// An event that a mod sends is waiting in one cell only, the one it is about.
#[test]
fn a_mod_event_waits_in_one_cell() {
    for (sent_from, about, heard_in) in [(A, B, B), (B, B, B), (B, CellId(9), B)] {
        let mut universe = universe(&arenas(&[A, B]), 1);
        step(&mut universe, 1);
        let event = sim::DeferredModEvent {
            emitter_mod_index: 0,
            emitter_priority: 0,
            sequence: 1,
            tick: 1,
            cell: about,
            actors: [None; 2],
            topic: "test.cells/hello".into(),
            payload: vec![5],
        };
        assert!(universe.queue_cell_intent(sent_from, CampaignIntent::EmitModEvent(event)));
        universe.flush_pending_intents();
        let waiting = [A, B].map(|cell| snapshot(&mut universe, cell).deferred_mod_events.len());
        assert_eq!(waiting, [A, B].map(|cell| usize::from(cell == heard_in)));
    }
}

/// Resuming ends a pause that a mod asked for, in every cell.
#[test]
fn resuming_ends_the_pause_of_a_mod() {
    let mut universe = universe(&arenas(&[A, B]), 1);
    let running = step(&mut universe, 1).time_ms;
    edit(&mut universe, B, |snapshot| {
        snapshot.paused_by = Some(Seat(0));
        snapshot.mod_pause = Some(sim::ModPause {
            owner_mod: 0,
            reason_tag: 1,
        });
    });
    universe.flush_pending_intents();
    let paused = step(&mut universe, 2);
    assert_eq!(paused.time_ms, step(&mut universe, 3).time_ms);
    assert!((paused.snapshots.values()).all(|cell| cell.paused_by == Some(Seat(0))));

    let mut resume = TickInput::default();
    resume.act(Seat(0), sim::action::Action::Resume);
    let resumed = universe.step(4, &resume, 8, StepReason::Authority);
    assert_eq!(resumed.time_ms, paused.time_ms + 8);
    assert!(resumed.time_ms > running);
    for (id, cell) in &resumed.snapshots {
        assert_eq!((cell.paused_by, &cell.mod_pause), (None, &None), "{id:?}");
    }
    assert_eq!(step(&mut universe, 5).time_ms, resumed.time_ms + 8);
}

/// A shot from another cell takes a character's last hit points as any other
/// blow does: a stranger dies, and the player's character goes down.
#[test]
fn a_shot_from_another_cell_can_kill() {
    use sim::combat::fighter::Life;
    for (player, expected) in [(false, Life::Dead), (true, Life::Downed)] {
        let mut universe = universe(&arenas(&[A, B]), 2);
        step(&mut universe, 1);
        let (shooter, seated) = (
            avatar(&mut universe, Seat(0)),
            avatar(&mut universe, Seat(1)),
        );
        assert!(universe.rehome_entity(seated, A, B));
        let stranger = crate::commoner(&mut universe, B);
        let target = if player { seated } else { stranger };
        assert!(universe.queue_cell_intent(
            A,
            CampaignIntent::CrossCellRangedEffect {
                source_cell: A,
                target_cell: B,
                attacker: shooter,
                target,
                damage: 1_000_000,
                knockdown_ms: 500,
                spell_row: None,
            },
        ));
        universe.flush_pending_intents();
        let hit = snapshot(&mut universe, B);
        let fighter = hit.get(target).and_then(|body| body.fighter).expect("body");
        assert_eq!(fighter.life, expected);
        assert!(fighter.hp <= 0, "{} hit points left", fighter.hp);
        assert_eq!(fighter.last_attacker.map(|(who, _)| who), Some(shooter));
        step(&mut universe, 2);
    }
}

/// A cell that cannot be brought back stays put away, so a second try works.
#[test]
fn a_cell_that_fails_to_return_is_not_lost() {
    let ground = approved_tests::proving_ground();
    let mut universe = universe(&[(A, Level::arena()), (B, ground.clone())], 1);
    step(&mut universe, 1);
    universe.demote_cell(B).expect("nobody is in it");
    let config = sim::WorldConfig::one_seat();
    let mut enter = |level: &Level| {
        let entered = universe.activate_cell(B, crate::frame(B, 1), level.clone(), config);
        (entered.is_ok(), universe.stashed_cells().contains_key(&B))
    };
    assert_eq!(enter(&Level::arena()), (false, true), "the wrong level");
    assert_eq!(enter(&ground), (true, false));
}

/// What two cells changed since the last tick, and nobody has added up yet, is
/// in a save. It is not lost either when one of the cells goes back to a
/// checkpoint of that moment.
#[test]
fn changes_between_ticks_are_kept() {
    type Keeps = fn(&mut Universe, &Level);
    let keeps: [(&str, Keeps); 2] = [
        ("save", |universe, level| {
            *universe = load(&save(universe), level);
        }),
        ("checkpoint", |universe, level| {
            let parts = universe.checkpoint_cell(B).expect("active cell");
            (universe.restore_cell_checkpoint(&parts, level.clone())).expect("it restores");
        }),
    ];
    let level = approved_tests::proving_ground().with_scripts(library());
    for (name, keep) in keeps {
        let mut universe = universe(&[A, B].map(|cell| (cell, level.clone())), 1);
        step(&mut universe, 1);
        universe.with_cell_script_state_mut(A, |state| state.gold = 500);
        universe.with_cell_script_state_mut(B, |state| state.chemicals = 7);
        assert!(universe.queue_cell_intent(B, CampaignIntent::GoldDelta(75)));
        keep(&mut universe, &level);
        for tick in 2..4 {
            step(&mut universe, tick);
            let scripts = &universe.campaign().scripts;
            assert_eq!(
                [scripts.gold, scripts.chemicals],
                [575, 7],
                "{name}, tick {tick}"
            );
        }
    }
}

/// The modules that the party left before it had several cells are in a save
/// once, and every cell has them after the load.
#[test]
fn the_modules_left_are_in_a_save() {
    let level = approved_tests::proving_ground();
    let mut live = universe(&[(A, level.clone())], 1);
    step(&mut live, 1);
    edit(&mut live, A, |cell| {
        // None of the cells below is an area of this module. A cell that is one takes its module
        // out of the modules left.
        let mut place = cell.place.clone().expect("the cell has a module");
        place.module = "left_before".into();
        let left = Stashed {
            place,
            entities: cell.entities.clone(),
            spawned: Vec::new(),
            roster: None,
            mod_components: Vec::new(),
            authority_components: Vec::new(),
            awaited: Vec::new(),
            crafts: Vec::new(),
        };
        cell.stash = Stash::new(vec![left]);
    });
    crate::ids::enter(&mut live, B, level.clone()).expect("room for it");
    step(&mut live, 2);

    let head = save(&mut live);
    assert_eq!(head.modules_left.len(), 1);
    for parts in head.active_cells.values() {
        let state = parts.decode_state().expect("it reads back");
        assert_eq!(state.snapshot.stash.len(), 0, "it is there only once");
    }
    let mut loaded = load(&head, &level);
    for tick in 3..20 {
        let hashes = [&mut live, &mut loaded].map(|one| step(one, tick).universe_hash());
        assert_eq!(hashes[0], hashes[1], "tick {tick}");
    }
    crate::ids::enter(&mut loaded, C, level).expect("room for it");
    let before = snapshot(&mut live, A).stash;
    assert_eq!(before.len(), 1);
    for cell in [A, B, C] {
        let stash = snapshot(&mut loaded, cell).stash;
        assert_eq!(stash.bytes(), before.bytes(), "{cell:?}");
    }
}

/// Three cells explore maps in one tick. The first cell's module is the last by
/// name, and the other two cells are of the same module.
#[test]
fn maps_that_several_cells_explore_can_be_read_again() {
    let mut universe = universe(&arenas(&[A, B, C]), 1);
    let explores = [(A, "tar_m02aa", 0), (B, "danm13", 1), (C, "danm13", 2)];
    for (cell, module, explored) in explores {
        edit(&mut universe, cell, |snapshot| {
            let map = Explored::from_cells(module, [4, 4], |column, _| column == explored);
            snapshot.explored = Arc::new(vec![map]);
        });
    }
    step(&mut universe, 1);
    for cell in [A, B, C] {
        let bytes = snapshot(&mut universe, cell).encode();
        let read = Snapshot::decode(&bytes).expect("the maps are in order");
        let columns = |module: &str| {
            let map = of(&read.explored, module).expect("every cell has it");
            [0, 1, 2, 3].map(|column| map.explored(column, 0))
        };
        assert_eq!(columns("tar_m02aa"), [true, false, false, false]);
        assert_eq!(columns("danm13"), [false, true, true, false]);
    }
}
