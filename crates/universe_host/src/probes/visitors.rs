//! Creatures that a module placed, in a cell whose level does not know them.

use collision::UNIT;
use net::probes::Probes;
use sim::combat::sheet::factions::{FRIENDLY_1, NEUTRAL};
use sim::ground_nav::NavGoalEntry;
use sim::interest::AddedInterest;
use sim::module::ObjectData;
use sim::script::actions::Goal;
use sim::{CellId, Kind, Level, Seat, SimId};

use super::Session;
use super::modules::{creature, module};
use super::player::Player;
use super::players::wait_ready;
use super::rig::{Rig, begins, change_world};
use super::sessions::{A, B, DOOR, two_and_one};

/// Every session of this file with its name.
pub const SESSIONS: &[Session] = &[("creatures visit a cell with another level", visits)];

/// The creatures go beside the lanes of the players, in sim units along y.
const LANE: f32 = -80.0;

/// The arena as the module `name`. The creatures find their way on the floor
/// between its block and its stairs.
fn arena(name: &str, creatures: &[&ObjectData]) -> Level {
    let floor = ([-6.0, -6.0], [3.9, 6.0], 0.0);
    let creatures = creatures.iter().copied().cloned().collect();
    module(Level::arena(), name, floor, creatures)
}

/// Lets `who`, which is in the cell `from`, run into the doorway to `to`.
fn send(rig: &mut Rig, who: SimId, from: CellId, to: CellId) {
    rig.change(|universe| {
        change_world(universe, from, |world| {
            let height = world.get(who).expect("it is there").position[2];
            let way = begins(to) - begins(from);
            let goal = Goal {
                point: [(DOOR + 20.0) * way.signum(), LANE, height / UNIT],
                range: 10.0,
                run: true,
            };
            let entry = NavGoalEntry {
                goal,
                target: None,
                face_target: false,
                owner_mod: 0,
            };
            world.mod_nav_goals.push((who, entry));
        });
    });
    rig.wait_for("the creature is in the other cell", |rig| {
        number(rig, who, to).is_some()
    });
    rig.run(1.0);
}

/// The number of `who` among the objects of `cell` on the host.
fn number(rig: &Rig, who: SimId, cell: CellId) -> Option<u32> {
    match rig.world(cell)?.get(who)?.kind {
        Kind::Object(_, number) => Some(number),
        _ => None,
    }
}

fn visits(probes: &mut Probes) {
    let at = |x: f32| [x, LANE * UNIT, 0.0];
    let captain = creature("The Captain", 41, NEUTRAL, at(-3.0));
    let cook = creature("The Cook", 107, FRIENDLY_1, at(-4.0));
    let guard = creature("The Guard", 12, NEUTRAL, at(1.0));
    let mut setup = two_and_one(2, [0; 3], AddedInterest::default());
    setup.added.windows = [Seat(0), Seat(1)].map(|seat| (seat, vec![A, B])).into();
    setup.cells[0].level = arena("m_here", &[&captain, &cook]);
    setup.cells[1].level = arena("m_there", &[&guard]);
    let mut known = Vec::new();
    let mut rig = Rig::new(setup, |universe| {
        for (cell, placed) in [(A, vec![&captain, &cook]), (B, vec![&guard])] {
            let world = universe.cell_mut(cell).expect("it is active").snapshot();
            for entity in &world.entities {
                if let Kind::Object(_, number) = entity.kind {
                    known.push((entity.id, placed[number as usize].clone()));
                }
            }
        }
    });
    let id = |name: &str| known.iter().find(|(_, facts)| facts.name == name);
    let [captain, cook, guard] =
        ["The Captain", "The Cook", "The Guard"].map(|name| id(name).expect("it was placed").0);
    rig.gather_players(1, &Player::config());
    rig.players[0].known.clone_from(&known);
    wait_ready(&mut rig, 0, &[A, B]);
    let mut numbers = Vec::new();
    // The second player comes while the captain is a visitor.
    send(&mut rig, captain, A, B);
    numbers.push(number(&rig, captain, B));
    let late = rig.join_player(Player::config());
    rig.players[late].known.clone_from(&known);
    rig.wait_for("the second player plays", |rig| {
        rig.players[late].client.predicted().is_some()
    });
    wait_ready(&mut rig, 1, &[A, B]);
    // Another one gets the number of the captain, and dies.
    send(&mut rig, captain, B, A);
    send(&mut rig, cook, A, B);
    numbers.push(number(&rig, cook, B));
    rig.change(|universe| {
        change_world(universe, B, |world| {
            world.entities.retain(|entity| entity.id != cook);
        });
    });
    rig.run(0.5);
    send(&mut rig, captain, A, B);
    numbers.push(number(&rig, captain, B));
    // The two cells are visited at the same time.
    send(&mut rig, guard, B, A);
    rig.run(1.0);
    let everywhere = |player: &Player| {
        let mut both = [A, B].iter().flat_map(|cell| {
            let who = [captain, cook, guard];
            who.map(|id| player.found.contains_key(&(*cell, id)))
        });
        both.all(|found| found)
    };
    let everywhere = rig.players.iter().all(everywhere);
    let ready = (0..2).all(|at| [A, B].iter().all(|cell| rig.players[at].is_ready(*cell)));
    let looked: Vec<u32> = (rig.players.iter())
        .map(|player| player.found.values().sum())
        .collect();
    rig.end(
        probes,
        "creatures visit a cell with another level",
        "every client builds a world from every snapshot, and each creature has the name, the appearance and the faction that its own module gave it, also when it has the number of another one who was there before",
        everywhere && ready && numbers == [Some(1); 3],
        &format!("numbers of the visitors: {numbers:?}; each client saw every creature in both cells: {everywhere}; creatures looked at in snapshots: {looked:?}"),
    );
}
