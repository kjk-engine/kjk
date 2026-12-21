//! Scripts in the cells of a universe.

use std::collections::BTreeMap;

use collision::UNIT;
use fmt_odyssey::ncs::{Const, Op};
use script_ncs::asm::Asm;
use script_ncs::catalog::Catalog;
use script_ncs::vm::ObjectId;
use sim::combat::sheet::Sheet;
use sim::inventory::{Held, ItemFacts};
use sim::module::{ObjectData, ObjectKind, Placement};
use sim::script::{Library, Pending, Talents};
use sim::{CellId, Kind, Level, Seat, Universe, WorldConfig, id_space};

use crate::{A, B, C, avatar, edit, library, snapshot, step, universe, with_module};

const FUNCTIONS: &str = "\
// 0
object GetArea(object oTarget);
// 1
void SignalEvent(object oObject, event evToRun);
// 2
event EventUserDefined(int nUserDefinedEventNumber);
// 3
int GetUserDefinedEventNumber();
// 4
void IncrementGlobalNumber(string sIdentifier, int nAmount);
";

/// The number of the event that `signals` sends.
const EVENT: i32 = 7;

/// A module with two scripts. `signals` runs
/// `SignalEvent(GetArea(OBJECT_SELF), EventUserDefined(7))`, and the area's
/// `OnUserDefined` adds the number of the event it hears to the global `HEARD`.
fn talkative() -> Level {
    let call = |routine, args| Op::Action { routine, args };
    let script = |ops: &[Op]| {
        let mut asm = Asm::default();
        for op in ops {
            asm.op(op.clone());
        }
        asm.op(Op::Retn);
        asm.build()
    };
    let signals = script(&[
        Op::Const(Const::Int(EVENT)),
        call(2, 1),
        Op::Const(Const::Object(0)),
        call(0, 1),
        call(1, 2),
    ]);
    let hears = script(&[
        call(3, 0),
        Op::Const(Const::String(b"HEARD".to_vec())),
        call(4, 2),
    ]);
    let scripts = BTreeMap::from([("signals".into(), signals), ("hears".into(), hears)]);
    let catalog = Catalog::parse(FUNCTIONS).expect("the declarations parse");
    let library = Library::new(catalog, scripts, Talents::default());
    let area_scripts = vec![("OnUserDefined".into(), "hears".into())];
    with_module(&approved_tests::proving_ground(), |module| {
        module.area_scripts = area_scripts;
    })
    .with_scripts(library)
}

fn signal(universe: &mut Universe, cell: CellId) {
    let area = ObjectId(id_space::area_object_id(CellId::ROOT));
    let mut run = Pending::new("signals", area);
    run.origin_cell = cell;
    universe.with_cell_script_state_mut(cell, |state| state.pending.push(run));
}

/// An event that a script sends to its area reaches the area's own script, once
/// and in the same cell, whatever numbers the cells have.
#[test]
fn events_reach_the_area_of_their_own_cell() {
    let sets: [&[CellId]; 5] = [&[A], &[A, B], &[B], &[CellId(3), CellId(5)], &[A, B, C]];
    for cells in sets {
        let levels: Vec<_> = cells.iter().map(|cell| (*cell, talkative())).collect();
        let mut universe = universe(&levels, 1);
        for (round, senders) in [cells, &cells[..1]].into_iter().enumerate() {
            for cell in senders {
                signal(&mut universe, *cell);
            }
            for tick in 1..=4 {
                step(&mut universe, round as u64 * 4 + tick);
            }
        }
        let heard = sim::script::global(&universe.campaign().scripts.numbers, "HEARD").copied();
        let events = cells.len() as i32 + 1;
        assert_eq!(heard, Some(events * EVENT), "in the cells {cells:?}");
    }
}

/// A module that comes alive in a second cell brings its creatures and their
/// items. They stay after a step, and coming back does not make them again.
#[test]
fn a_new_cell_keeps_what_its_module_brings() {
    let mut blade = ItemFacts::plain("g_w_shortswrd01");
    blade.stacking = 1;
    let library = library().with_items(sim::inventory::Catalog::new([blade]));
    let level = with_module(&approved_tests::proving_ground(), |module| {
        let at = sim::determinism::ground_point(-6.0, 0.0, 0.0);
        let guard = ObjectData {
            kind: ObjectKind::Creature,
            sheet: Some(Sheet::commoner()),
            inventory: vec![Held {
                template: "g_w_shortswrd01".into(),
                stack: 1,
                slot: None,
                droppable: true,
                infinite: false,
            }],
            ..ObjectData::unknown("guard", at, 0.0)
        };
        module.placements.push(Placement::Own(guard));
    })
    .with_scripts(library);

    let mut universe = universe(&[(A, Level::arena()), (B, level.clone())], 1);
    let count = |universe: &mut Universe| {
        let creatures = (snapshot(universe, B).entities.iter())
            .filter(|entity| matches!(entity.kind, Kind::Object(ObjectKind::Creature, _)))
            .count();
        let blades = |state: &sim::script::State| {
            let items = state.items.values();
            items.filter(|item| item.is("g_w_shortswrd01")).count()
        };
        let cells = [A, B].map(|cell| blades(universe.cell_script_state(cell).expect("cell")));
        (creatures, cells)
    };
    assert_eq!(count(&mut universe), (1, [1, 1]), "as it comes alive");
    step(&mut universe, 1);
    assert_eq!(count(&mut universe), (1, [1, 1]), "after a step");

    universe.demote_cell(B).expect("nobody is in it");
    step(&mut universe, 2);
    let config = WorldConfig::one_seat();
    (universe.activate_cell(B, crate::frame(B, 1), level, config)).expect("it returns");
    step(&mut universe, 3);
    assert_eq!(count(&mut universe), (1, [1, 1]), "after it came back");
}

/// The players' ready check at a way out stands while the other cells, which
/// do not have that way out, run on.
#[test]
fn a_ready_check_stands_while_another_cell_runs() {
    let ground = approved_tests::proving_ground();
    let mut universe = universe(&[(A, ground), (B, Level::arena())], 2);
    step(&mut universe, 1);
    let leader = avatar(&mut universe, Seat(0));
    // In the middle of the trigger that leads out.
    let [x, y, _] = sim::determinism::ground_point(5.5, 0.0, 0.0).map(|metres| metres / UNIT);
    edit(&mut universe, A, |snapshot| {
        let body = (snapshot.entities.iter_mut()).find(|entity| entity.id == leader);
        let player = body.and_then(|body| body.player.as_mut()).expect("a body");
        player.origin = [x, y, player.origin[2]];
    });
    for tick in 2..20 {
        let ready = step(&mut universe, tick).snapshots[&A].ready.clone();
        let asked = ready.map(|check| (check.module, check.ready));
        assert_eq!(asked, Some(("elsewhere".into(), 1)), "at tick {tick}");
    }
}
