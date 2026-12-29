//! A universe can run for weeks. It forgets what nobody can ask for any more.

use sim::combat::Life;
use sim::inventory::{FIRST_ITEM, Item};

use crate::{A, B, commoner, edit, item, library, step, universe};

/// A number that no script uses for what an object did last.
const LAST: u8 = 200;

/// The cell has a dead character for as long as its body lies there. Ten seconds later at the
/// latest it keeps nothing of it.
#[test]
fn a_cell_forgets_the_dead() {
    let level = approved_tests::proving_ground().with_scripts(library());
    let mut universe = universe(&[A, B].map(|cell| (cell, level.clone())), 1);
    let [dead, living] = [0, 1].map(|_| commoner(&mut universe, A).0);
    step(&mut universe, 1);

    let sim = universe.cell_mut(A).expect("active cell").sim_mut();
    let mut scripts = sim.script_state().clone();
    for who in [dead, living] {
        // Nobody can take it from the body, so no remains are left either.
        let worn = Item {
            droppable: false,
            ..item("g_w_blstrpstl001", who, 1)
        };
        scripts.items.insert(FIRST_ITEM + who, worn);
        scripts.last.insert((who, LAST), 7);
    }
    scripts.watch.attacked.insert((living, dead), 8);
    sim.set_script_state(scripts);
    edit(&mut universe, A, |cell| {
        let mut all = cell.entities.iter_mut();
        let body = all.find(|entity| entity.id.0 == dead).expect("a body");
        let fighter = body.fighter.as_mut().expect("a fighter");
        (fighter.hp, fighter.life) = (0, Life::Dead);
    });

    for tick in 2..=1_250 {
        step(&mut universe, tick);
    }
    let scripts = universe.cell_script_state(A).expect("active cell");
    let known = [dead, living].map(|who| {
        (
            scripts.watch.seen.contains_key(&who),
            scripts.items.ids_held_by(who).len(),
            scripts.last.contains_key(&(who, LAST)),
        )
    });
    assert_eq!(known, [(false, 0, false), (true, 1, true)]);
    let hits = &scripts.watch.attacked;
    assert!(!hits.contains_key(&(living, dead)), "{hits:?}");
}

#[test]
fn a_host_forgets_the_cells_that_nobody_needs() {
    approved_tests::init_stage_plugins();
    universe_host::host::probes::a_host_forgets_the_cells_that_nobody_needs();
}
