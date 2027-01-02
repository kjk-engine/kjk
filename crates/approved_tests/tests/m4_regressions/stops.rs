//! Who stops for whom: conversations, scripts that send players to another
//! module, and how many cells there are at once.

use std::collections::BTreeMap;

use approved_tests::dialogue::{dialogue, line, link};
use script_ncs::vm::ObjectId;
use sim::pazaak::{Card, Match, Phase, SIDE_DECK};
use sim::script::dialogue::{Conversation, Pick, Start, answer};
use sim::{
    CampaignIntent, CellId, Command, Level, MAX_ACTIVE_CELLS, ModuleTransition,
    RecordedCellLifecycle, Seat, SimId, StepReason, TickInput, TimeRule, TransitionRule, Universe,
    UniverseHead, UniverseMode, UniverseRecording, WorldConfig,
};

use crate::trades::trade;
use crate::{
    A, B, C, arenas, avatar, commoner, frame, library, load, move_over, origin, run_script, save,
    scripted, snapshot, step, universe,
};

/// An area whose people can say a line that has two answers.
pub fn talking() -> Level {
    let mut greets = line("vo_hello", 1);
    greets.links = vec![link(0), link(1)];
    let talk = dialogue(vec![greets], vec![line("vo_yes", 2), line("vo_no", 3)]);
    let library = library().with_dialogues([("talk".to_string(), talk)].into(), BTreeMap::new());
    approved_tests::proving_ground().with_scripts(library)
}

/// Lets `speaker` start its conversation with `player` in the next tick.
pub fn speak(universe: &mut Universe, cell: CellId, speaker: SimId, player: SimId) {
    universe.with_cell_script_state_mut(cell, |state| {
        state.talk.asked.push(Start {
            owner: ObjectId(speaker.0),
            pc: ObjectId(player.0),
            asker: ObjectId::INVALID,
            partner: ObjectId::INVALID,
            dialog: "talk".into(),
            bark: false,
            cue: None,
            after_talk: None,
        });
    });
}

fn talks(universe: &Universe, cell: CellId) -> &[Conversation] {
    let state = universe.cell_script_state(cell).expect("an active cell");
    &state.talk.conversations
}

/// The player of seat 1 answers in cell B, and seat 0 plays in cell A. Each
/// answer is heard, whichever tick it comes in.
#[test]
fn an_answer_is_heard_in_every_tick() {
    for wait in 0..2 {
        let mut universe = universe(&[(A, talking()), (B, talking())], 2);
        step(&mut universe, 1);
        let player = avatar(&mut universe, Seat(1));
        move_over(&mut universe, player, A, B);
        let speaker = commoner(&mut universe, B);
        speak(&mut universe, B, speaker, player);
        let mut tick = 2;
        let mut hold = |reply: u8, ticks: u64| {
            let mut input = TickInput::default();
            let command = Command {
                reply,
                ..Command::default()
            };
            for seat in [0, 1] {
                input.insert(Seat(seat), command);
            }
            for _ in 0..ticks {
                universe.step(tick, &input, 8, StepReason::Authority);
                tick += 1;
            }
            talks(&universe, B).len()
        };
        assert_eq!(hold(0, 4 + wait), 1, "{wait}: they talk");
        let replies = answer(0, Pick::Reply(0));
        assert_eq!(hold(replies, 4), 0, "{wait}: the reply ends it");
    }
}

/// A universe goes back to one cell. The cell then no longer goes by what the
/// universe told it about the seats, so it forgets the answers of seat 1 when
/// that player leaves the game.
#[test]
fn a_cell_alone_forgets_what_the_universe_told_it() {
    let mut universe = universe(&[(A, talking())], 2);
    let mut heard_after = |tick: u64, seats: &[u8]| {
        let mut input = TickInput::default();
        for seat in seats {
            input.insert(Seat(*seat), Command::default());
        }
        universe.step(tick, &input, 8, StepReason::Authority);
        (universe.set_mode(UniverseMode::SingleCell)).expect("one cell is fine");
        let state = universe.cell_script_state(A).expect("cell A");
        state.talk.heard.keys().copied().collect::<Vec<u32>>()
    };
    assert_eq!(heard_after(1, &[0, 1]), [0, 1]);
    assert_eq!(heard_after(2, &[0]), [0]);
}

/// A script starts a conversation with the player in seat 0. Seat 1 is in the
/// same cell and stops too, but not where the frame says that time is shared.
/// Seat 2 is in another cell and never stops for it.
#[test]
fn a_conversation_stops_a_cell_by_its_time_rule() {
    for (time, stops) in [(TimeRule::Story, true), (TimeRule::Shared, false)] {
        let mut universe = universe(&[(A, talking())], 3);
        let mut there = frame(B, 1);
        there.time = time;
        (universe.activate_cell(B, there, talking(), WorldConfig::one_seat()))
            .expect("room for it");
        step(&mut universe, 1);
        let [player, listener] = [0, 1].map(|seat| avatar(&mut universe, Seat(seat)));
        for body in [player, listener] {
            move_over(&mut universe, body, A, B);
        }
        let speaker = commoner(&mut universe, B);
        speak(&mut universe, B, speaker, player);
        for tick in 2..6 {
            step(&mut universe, tick);
        }
        assert_eq!(talks(&universe, B).len(), 1, "{time:?}: they talk");
        assert_eq!(snapshot(&mut universe, B).holds_world(), stops, "{time:?}");
        let mut universe = load(&save(&mut universe), &talking());
        let places = |universe: &mut Universe| {
            [0, 1, 2].map(|seat| {
                let body = avatar(universe, Seat(seat));
                let cell = universe.entity_cell(body).expect("it is in a cell");
                *origin(&mut snapshot(universe, cell), body)
            })
        };
        let before = places(&mut universe);
        let walks = Command {
            forward: 127,
            ..Command::default()
        };
        let mut input = TickInput::default();
        for seat in [0, 1, 2] {
            input.insert(Seat(seat), walks);
        }
        for tick in 6..30 {
            universe.step(tick, &input, 8, StepReason::Authority);
        }
        let after = places(&mut universe);
        let stood = [0, 1, 2].map(|seat| before[seat][..2] == after[seat][..2]);
        assert_eq!(stood, [true, stops, false], "{time:?}");
    }
}

/// A match of `player` with a wager on the table.
fn wagered(player: u32, wager: i32) -> Match {
    let card = Card::of(1).expect("a card");
    let new = Match::new(
        [card; SIDE_DECK],
        Vec::new(),
        (100, 100),
        false,
        <_>::default(),
    );
    Match {
        player,
        wager,
        phase: Phase::Play,
        ..new
    }
}

fn leave(universe: &mut Universe, cell: CellId, module: &str) {
    let request = CampaignIntent::RequestStartNewModule {
        module: module.into(),
        entry: Some("wp".into()),
    };
    assert!(universe.queue_cell_intent(cell, request));
}

/// `StartNewModule` moves everybody, or only the players of the cell whose
/// script called it. Those who leave stop what they do, and get back what they
/// wagered. The first script to ask for a group of players wins, and a save
/// remembers all of it.
#[test]
fn a_module_change_moves_everybody_or_one_cell() {
    for (rule, groups) in [
        (TransitionRule::Everybody, vec![(None, "m_b1")]),
        (
            TransitionRule::CallersCell,
            vec![(Some(B), "m_b1"), (Some(C), "m_c")],
        ),
    ] {
        let mut universe = universe(&arenas(&[A, B, C]), 1);
        universe.set_transition_rule(rule);
        step(&mut universe, 1);
        for cell in [A, B, C] {
            universe.with_cell_script_state_mut(cell, |state| {
                state.pazaak.push(wagered(cell.0, 10));
                state.trades.insert(cell.0, trade(0));
                state.talk.conversations.push(Conversation::default());
            });
        }
        for (cell, module) in [(C, "m_c"), (B, "m_b1"), (B, "m_b2")] {
            leave(&mut universe, cell, module);
        }
        let gold = universe.campaign().scripts.gold;
        universe.flush_pending_intents();

        let leaves = |cell| {
            groups
                .iter()
                .any(|(who, _)| who.is_none_or(|who| who == cell))
        };
        for cell in [A, B, C] {
            let state = universe.cell_script_state(cell).expect("active cell");
            let busy = [
                state.pazaak.is_empty(),
                state.trades.is_empty(),
                state.talk.conversations.is_empty(),
            ];
            assert_eq!(busy, [leaves(cell); 3], "{rule:?}, {cell:?}");
        }
        let returned = 10 * [A, B, C].into_iter().filter(|cell| leaves(*cell)).count() as i32;
        assert_eq!(universe.campaign().scripts.gold, gold + returned);

        let expected: Vec<_> = (groups.iter())
            .map(|&(cell, module)| ModuleTransition {
                cell,
                module: module.into(),
                waypoint: "wp".into(),
            })
            .collect();
        let mut loaded = load(&save(&mut universe), &Level::arena());
        for universe in [&mut universe, &mut loaded] {
            assert_eq!(universe.transition_rule(), rule);
            assert_eq!(universe.module_transitions(), expected);
            let taken: Vec<_> = std::iter::from_fn(|| universe.take_module_transition()).collect();
            assert_eq!(taken, expected);
        }
    }
}

/// When the host does not move the players of a cell, it takes the request out
/// of the universe. What the players do afterwards goes on, and another cell's
/// request stays. A recording has the refusal.
#[test]
fn a_refused_module_ends_nothing_more() {
    for refuses in [true, false] {
        let mut universe = universe(&[A, B, C].map(|cell| (cell, talking())), 1);
        universe.set_transition_rule(TransitionRule::CallersCell);
        step(&mut universe, 1);
        let player = avatar(&mut universe, Seat(0));
        move_over(&mut universe, player, A, B);
        let speaker = commoner(&mut universe, B);
        leave(&mut universe, B, "m_b");
        leave(&mut universe, C, "m_c");
        universe.flush_pending_intents();
        speak(&mut universe, B, speaker, player);

        let mut recording = UniverseRecording::start(&mut universe);
        let mut lifecycle = Vec::new();
        if refuses {
            assert!(universe.refuse_module_transition(B));
            assert!(!universe.refuse_module_transition(B), "it is gone");
            assert!(!universe.refuse_module_transition(A), "it never asked");
            lifecycle.push(RecordedCellLifecycle::RefuseModule { cell: B });
        }
        let cells: Vec<_> = (universe.module_transitions().iter())
            .map(|asked| asked.cell)
            .collect();
        assert_eq!(cells.contains(&Some(B)), !refuses);
        assert!(cells.contains(&Some(C)));
        for tick in 2..5 {
            let stepped = step(&mut universe, tick);
            let changes = std::mem::take(&mut lifecycle);
            recording.push_tick(tick, 8, TickInput::default(), changes, &stepped);
        }
        assert_eq!(talks(&universe, B).len(), usize::from(refuses));

        let bytes = recording.encode();
        let mut recording = UniverseRecording::decode(&bytes).expect("it reads back");
        assert_eq!(recording.replay(|_| talking()).err(), None);
        recording.ticks[0].lifecycle.clear();
        assert_eq!(recording.replay(|_| talking()).is_err(), refuses);
    }
}

/// The universe hears of a module change also when it has only one active cell,
/// and nobody else is anywhere.
#[test]
fn a_script_in_the_only_cell_can_change_the_module() {
    let leaves = r#"StartNewModule("m_next", "wp_start");"#;
    let level = approved_tests::proving_ground().with_scripts(scripted([("leaves", leaves)]));
    let mut universe = universe(&[(A, level)], 1);
    step(&mut universe, 1);
    let player = avatar(&mut universe, Seat(0));
    run_script(&mut universe, A, "leaves", ObjectId(player.0));
    step(&mut universe, 2);
    let expected = ModuleTransition {
        cell: None,
        module: "m_next".into(),
        waypoint: "wp_start".into(),
    };
    assert_eq!(universe.module_transitions(), [expected]);
}

/// A universe steps up to 257 cells at once. That is one cell, and four more for each of 64 seats,
/// because a player is never sent more than four. It says no to one more than it was made for. A
/// save keeps the number.
#[test]
fn a_universe_has_as_many_cells_as_it_was_made_for() {
    assert_eq!(MAX_ACTIVE_CELLS, 257);
    assert_eq!(MAX_ACTIVE_CELLS, sim::cells_for(sim::MAX_SEATS));
    assert_eq!([1, 3, 4, 32].map(sim::cells_for), [16, 16, 17, 129]);
    approved_tests::init_stage_plugins();
    for limit in [2, MAX_ACTIVE_CELLS] {
        let (config, level) = (WorldConfig::one_seat(), Level::arena());
        let mut universe =
            Universe::new_multi_cell(limit, A, frame(A, 0), config, level.clone()).expect("cell A");
        let mut start = |number: u16| {
            let place = frame(CellId(number.into()), number.into());
            universe.activate_cell(place.id, place, level.clone(), config)
        };
        for number in 1..limit {
            start(number).expect("room for it");
        }
        let refused = start(limit).expect_err("one too many");
        assert!(refused.contains("max_active_cells"), "{refused}");
        step(&mut universe, 1);
        let mut loaded = load(&save(&mut universe), &level);
        assert_eq!(loaded.mode(), universe.mode());
        let hashes = [&mut universe, &mut loaded].map(|one| step(one, 2).universe_hash());
        assert_eq!(hashes[0], hashes[1]);
    }
}

/// Whoever asks for a number of cells that a universe cannot have gets an error
/// that names the number and the limit, and nothing changes.
#[test]
fn a_wrong_number_of_cells_is_an_error() {
    let mut universe = universe(&arenas(&[A, B, C]), 1);
    let before = universe.to_head().encode();
    for (asked, told) in [
        (0, "is 0, and it has to be from 1 to 257"),
        (2, "is 3, and it has to be from 1 to 2"),
        (258, "is 258, and it has to be from 1 to 257"),
        (u16::MAX, "is 65535, and it has to be from 1 to 257"),
    ] {
        let max_active_cells = asked;
        let mode = UniverseMode::MultiCell { max_active_cells };
        let mut head = universe.to_head();
        head.mode = mode;
        let mut errors = vec![
            universe.set_mode(mode).expect_err("switched").to_string(),
            (UniverseHead::decode(&head.encode()).expect_err("read")).to_string(),
        ];
        if asked != 2 {
            let (config, level) = (WorldConfig::one_seat(), Level::arena());
            let made = Universe::new_multi_cell(asked, A, frame(A, 0), config, level);
            errors.push(made.err().expect("made").to_string());
        }
        for error in errors {
            assert!(error.contains(told), "{error}");
        }
    }
    assert!(universe.to_head().encode() == before);
}
