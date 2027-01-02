//! Players who go to another module while the universe runs on
//! (`Universe::set_moves_players`).

use collision::UNIT;
use sim::{CampaignIntent, CellId, Level, Seat, SimId, TransitionRule, Universe};

use crate::{
    A, B, avatar, edit, move_over, origin, scripted, snapshot, step, universe, with_module,
};

/// What the scripts of the module and of its area count.
const COUNTED: [&str; 2] = ["CAME_TO_MODULE", "CAME_TO_AREA"];

/// How far from the closest player a companion may stand after the move, in metres.
const NEAR_M: f32 = 4.0;

/// The module of `cell`. Its scripts count who comes into it.
fn level(cell: CellId) -> Level {
    let counts = COUNTED.map(|name| format!(r#"IncrementGlobalNumber("{name}", 1);"#));
    let library = scripted([("to_module", &counts[0]), ("to_area", &counts[1])]);
    with_module(&approved_tests::proving_ground(), |module| {
        module.module_scripts = vec![("Mod_OnClientEntr".into(), "to_module".into())];
        module.area_scripts = vec![("OnEnter".into(), "to_area".into())];
    })
    .with_scripts(library)
    .renamed(&name(cell))
}

fn name(cell: CellId) -> String {
    format!("m_{}", cell.0)
}

/// How often the entry scripts of a module and of its area have run so far.
fn counted(universe: &Universe) -> [i32; 2] {
    let numbers = &universe.campaign().scripts.numbers;
    COUNTED.map(|name| sim::script::global(numbers, name).map_or(0, |count| *count))
}

/// A companion of the player in `seat`, in the same cell.
fn companion(universe: &mut Universe, seat: Seat) -> SimId {
    let cell = universe.seat_cell(seat).expect("the seat is in a cell");
    let player = avatar(universe, seat);
    let [x, y, z] = *origin(&mut snapshot(universe, cell), player);
    let beside = [x, y - 80.0, z];
    let id = universe.spawn_npc_in_cell(cell, "COMPANION", "n_common", beside, 500, 1);
    let id = id.expect("the cell has ids left");
    edit(universe, cell, |snapshot| {
        let body = (snapshot.entities.iter_mut()).find(|entity| entity.id == id);
        let fighter = body.and_then(|body| body.fighter.as_mut());
        fighter.expect("it can fight").mind.leader = Some(seat);
    });
    id
}

/// What a move of players did.
struct Moved {
    /// How often the scripts of the module and of the area ran because of it.
    ran: [i32; 2],
    /// Where the players and then their companions stood in the first moment, in sim units.
    stood: Vec<[f32; 3]>,
}

/// `players` players with a companion each go from the cell `from` to the cell `to`. With
/// `is_used`, one more player is there already and stays.
fn go((from, to): (CellId, CellId), players: u8, is_used: bool) -> Moved {
    let levels = [from, to].map(|cell| (cell, level(cell)));
    let mut universe = universe(&levels, players + u8::from(is_used));
    universe.set_moves_players(true);
    universe.set_transition_rule(TransitionRule::CallersCell);
    if is_used {
        let other = avatar(&mut universe, Seat(players));
        move_over(&mut universe, other, from, to);
    }
    let seats: Vec<Seat> = (0..players).map(Seat).collect();
    let mut who: Vec<SimId> = (seats.iter())
        .map(|seat| avatar(&mut universe, *seat))
        .collect();
    who.extend((seats.iter()).map(|seat| companion(&mut universe, *seat)));
    for tick in 1..=5 {
        step(&mut universe, tick);
    }
    let before = counted(&universe);
    let request = CampaignIntent::RequestStartNewModule {
        module: name(to),
        entry: None,
    };
    assert!(universe.queue_cell_intent(from, request));
    let mut tick = 5;
    while who.iter().any(|id| universe.entity_cell(*id) != Some(to)) {
        tick += 1;
        assert!(tick < 20, "they stay in {from:?}");
        step(&mut universe, tick);
    }
    let mut there = snapshot(&mut universe, to);
    let stood = who.iter().map(|id| *origin(&mut there, *id)).collect();
    for more in 1..=20 {
        step(&mut universe, tick + more);
    }
    let after = counted(&universe);
    Moved {
        ran: std::array::from_fn(|nth| after[nth] - before[nth]),
        stood,
    }
}

/// The entry script of the module runs once for each player who comes, and that of the area
/// once for each player and each companion. The number of the new cell can be higher or lower
/// than that of the old one, and somebody can be there already. Everybody stands in the same
/// places in all of these cases, with the companions close to their players.
#[test]
fn entry_scripts_run_once_for_everybody_who_comes() {
    for (players, is_used) in [(1, false), (2, false), (1, true), (2, true)] {
        let [up, down] = [(A, B), (B, A)].map(|way| go(way, players, is_used));
        let case = format!("{players} players, somebody is there: {is_used}");
        let expected = [i32::from(players), 2 * i32::from(players)];
        assert_eq!(down.ran, expected, "to a lower number, {case}");
        assert_eq!(up.ran, expected, "to a higher number, {case}");
        assert_eq!(up.stood, down.stood, "the places, {case}");
        let (own, companions) = up.stood.split_at(usize::from(players));
        for at in companions {
            let far = |other: &[f32; 3]| (at[0] - other[0]).hypot(at[1] - other[1]) * UNIT;
            let nearest = own.iter().map(far).fold(f32::INFINITY, f32::min);
            assert!(
                nearest < NEAR_M,
                "{at:?} is {nearest} m from {own:?}, {case}"
            );
        }
    }
}
