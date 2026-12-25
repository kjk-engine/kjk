//! A switch of the combat mode in a universe of several cells.

use std::sync::Arc;

use sim::action::Action;
use sim::hooks::{Hooks, ModHooks, ModeCaps, SimModeSpec};
use sim::script::dialogue::{Pick, answer};
use sim::{CellId, Command, Level, Seat, StepReason, TickInput, Universe};

use crate::stops::{speak, talking};
use crate::{A, B, avatar, commoner, edit, move_over, snapshot, step, universe};

/// The time for which the test's characters wait before their next blow.
const WAIT_MS: i32 = 60_000;

/// A mod with a combat mode of its own, which the first player can turn on and
/// off.
struct Switchable;

impl ModHooks for Switchable {
    fn digest(&self) -> [u8; 32] {
        [0x4E; 32]
    }

    fn hooks(&self) -> Hooks {
        let mut hooks = Hooks::default();
        hooks.mod_ids.insert(0, "test.mode".into());
        hooks.sim_modes.push(SimModeSpec {
            mod_index: 0,
            caps: ModeCaps::COMBAT_ACTION | ModeCaps::COMBAT_AI,
            ground_nav: true,
            switchable: true,
        });
        hooks
    }
}

fn switchable(level: Level) -> Level {
    level.with_mods(Some(Arc::new(Switchable)))
}

/// One tick in which the first player turns the mode on or off, and both players
/// answer with `reply`.
fn play(universe: &mut Universe, tick: u64, switch: Option<bool>, reply: u8) {
    let mut input = TickInput::default();
    if let Some(active) = switch {
        let mode = Action::SetModMode {
            mod_index: 0,
            active,
        };
        input.act(Seat(0), mode);
    }
    for seat in [0, 1] {
        let command = Command {
            reply,
            ..Command::default()
        };
        input.insert(Seat(seat), command);
    }
    universe.step(tick, &input, 8, StepReason::Authority);
}

/// The active modes of `cell`, how often they were switched, and whether a
/// switch waits.
fn modes(universe: &mut Universe, cell: CellId) -> (Vec<u16>, u32, bool) {
    let now = snapshot(universe, cell);
    let waits = now.pending_mode_switch.is_some();
    (now.active_sim_modes, now.mode_epoch, waits)
}

/// Every cell carries out the switch, also those that the first player is not
/// in: their characters end the blows that the old mode allowed.
#[test]
fn a_switch_of_the_combat_mode_reaches_every_cell() {
    for ids in [[A, B], [B, A]] {
        let mut universe = universe(&ids.map(|id| (id, switchable(Level::arena()))), 1);
        step(&mut universe, 1);
        for cell in ids {
            commoner(&mut universe, cell);
        }
        for (tick, active, switched) in [(2, true, 1), (4, false, 2)] {
            for cell in ids {
                edit(&mut universe, cell, |cell| {
                    for fighter in cell.entities.iter_mut().filter_map(|e| e.fighter.as_mut()) {
                        fighter.weapon_wait_ms = WAIT_MS;
                    }
                });
            }
            play(&mut universe, tick, Some(active), 0);
            step(&mut universe, tick + 1);
            for cell in ids {
                let case = format!("{ids:?}, {active}, {cell:?}");
                let on = if active { vec![0] } else { Vec::new() };
                assert_eq!(modes(&mut universe, cell), (on, switched, false), "{case}");
                let now = snapshot(&mut universe, cell);
                let fighters = now.entities.iter().filter_map(|e| e.fighter.as_ref());
                let waits: Vec<i32> = fighters.map(|fighter| fighter.weapon_wait_ms).collect();
                assert!(!waits.is_empty(), "{case}: nobody is there");
                assert!(waits.iter().all(|&wait| wait == 0), "{case}: {waits:?}");
            }
        }
    }
}

/// A conversation in one cell delays the switch in all of them. They switch
/// together when it ends.
#[test]
fn a_switch_of_the_combat_mode_waits_for_every_cell() {
    let level = switchable(talking());
    let mut universe = universe(&[(A, level.clone()), (B, level)], 2);
    step(&mut universe, 1);
    let player = avatar(&mut universe, Seat(1));
    move_over(&mut universe, player, A, B);
    let speaker = commoner(&mut universe, B);
    speak(&mut universe, B, speaker, player);
    for tick in 2..6 {
        play(&mut universe, tick, None, 0);
    }
    assert!(snapshot(&mut universe, B).holds_world(), "they talk");
    for tick in 6..10 {
        play(&mut universe, tick, (tick == 6).then_some(true), 0);
        let now = [A, B].map(|cell| modes(&mut universe, cell));
        assert_eq!(now, [A, B].map(|_| (Vec::new(), 0, true)), "tick {tick}");
    }
    for tick in 10..16 {
        play(&mut universe, tick, None, answer(0, Pick::Reply(0)));
        let [here, there] = [A, B].map(|cell| modes(&mut universe, cell));
        assert_eq!(here, there, "tick {tick}");
    }
    assert!(
        !snapshot(&mut universe, B).holds_world(),
        "the reply ends it"
    );
    assert_eq!(modes(&mut universe, B), (vec![0], 1, false));
}
