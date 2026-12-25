//! Those who came from another cell. They keep what they are and what they
//! have, wherever their cell goes, and they leave nothing behind.

use std::sync::Arc;

use sim::combat::sheet::Sheet;
use sim::module::{ObjectData, ObjectKind, Placement};
use sim::script::global;
use sim::visitors::MAX_VISITORS;
use sim::{
    CellId, Command, DecodeError, Instances, Kind, Level, Seat, SimId, SimWorld, Snapshot,
    StepReason, TickInput, Universe, Visitor, Visitors,
};

use crate::ids::enter;
use crate::{
    A, B, avatar, commoner, edit, load_cells, save, scripted, snapshot, step, universe, with_module,
};

/// The levels of A and B. Both have the script `beats`, which counts in the
/// global `BEATS`. A has the boss too, and B lacks its template.
fn level(cell: CellId) -> Level {
    let library = scripted([("beats", r#"IncrementGlobalNumber("BEATS", 1);"#)]);
    let ground = approved_tests::proving_ground().with_scripts(library);
    if cell != A {
        return ground;
    }
    with_module(&ground, |data| {
        data.placements.push(Placement::Own(ObjectData {
            kind: ObjectKind::Creature,
            sheet: Some(Sheet {
                max_hp: 400,
                ..Sheet::dev_jedi()
            }),
            template: "g_boss".into(),
            name: "The Boss".into(),
            scripts: vec![("ScriptHeartbeat".into(), "beats".into())],
            faction: 1,
            ..ObjectData::unknown("boss", sim::determinism::ground_point(-6.0, 0.0, 0.0), 0.0)
        }));
    })
}

/// A universe after its first tick, and the boss of A, who has 333 hit points
/// left of 400.
fn with_boss() -> (Universe, SimId) {
    let mut universe = universe(&[A, B].map(|cell| (cell, level(cell))), 1);
    step(&mut universe, 1);
    let there = snapshot(&mut universe, A);
    let creature = |kind| matches!(kind, Kind::Object(ObjectKind::Creature, _));
    let boss = (there.entities.iter()).find(|entity| creature(entity.kind));
    let boss = boss.expect("the boss came with its module").id;
    edit(&mut universe, A, |cell| {
        let boss = cell.entities.iter_mut().find(|entity| entity.id == boss);
        let fighter = boss.and_then(|boss| boss.fighter.as_mut());
        fighter.expect("the boss fights").hp = 333;
    });
    (universe, boss)
}

/// The visitors of `cell`, as a client reads them from what the host sent.
fn sent(universe: &Universe, cell: CellId) -> Visitors {
    let visitors = universe.cell(cell).expect("active cell").visitors();
    let received = Visitors::decode(&visitors.encode()).expect("a client can read them");
    assert_eq!(received, visitors);
    received
}

/// The facts and the hit points of `who` in `cell`, as a client sees them.
fn seen(universe: &mut Universe, cell: CellId, who: SimId) -> (ObjectData, i32) {
    let snapshot = snapshot(universe, cell);
    let visitors = sent(universe, cell);
    let level = universe.cell(cell).expect("active cell").sim().level();
    let table = Instances::with_visitors(level, &snapshot, &visitors);
    let entity = snapshot.get(who).expect("it is in the cell");
    let table = table.expect("they are the visitors of this cell");
    let facts = table.of_entity(entity).expect("it has facts").clone();
    assert_eq!(
        universe.cell_instance_tag(cell, who),
        Some(facts.tag.clone())
    );
    (facts, entity.fighter.expect("it fights").hp)
}

fn beats(universe: &Universe) -> i32 {
    let numbers = &universe.campaign().scripts.numbers;
    global(numbers, "BEATS").copied().unwrap_or(0)
}

/// What happens to a cell or to the boss in it.
#[derive(Debug, Clone, Copy)]
enum Way {
    Nothing,
    SaveAndLoad,
    StoredAndBack,
    Checkpoint,
    GoesHome,
}

impl Way {
    /// Does it. The result is the cell where the boss is then.
    fn happen(self, universe: &mut Universe, boss: SimId) -> CellId {
        match self {
            Way::Nothing => {}
            Way::SaveAndLoad => *universe = load_cells(&save(universe), level),
            Way::StoredAndBack => {
                universe.demote_cell(B).expect("no player is in it");
                step(universe, 3);
                enter(universe, B, level(B)).expect("it returns");
            }
            Way::Checkpoint => {
                let parts = universe.checkpoint_cell(B).expect("active cell");
                let parts = sim::CellParts::decode(&parts.encode()).expect("it reads back");
                (universe.restore_cell_checkpoint(&parts, level(B))).expect("it restores");
            }
            Way::GoesHome => {
                assert!(universe.rehome_entity(boss, B, A));
                return A;
            }
        }
        B
    }
}

/// A boss crosses to a cell whose module does not know it. It keeps its hit
/// points, its tag and its scripts, whatever happens to that cell. After that a
/// save and a load change nothing in 500 ticks, with a player beside it.
#[test]
fn a_boss_keeps_all_that_it_is() {
    use Way::*;
    for way in [Nothing, SaveAndLoad, StoredAndBack, Checkpoint, GoesHome] {
        let (mut live, boss) = with_boss();
        let before = seen(&mut live, A, boss);
        assert_eq!(before.0.sheet.as_ref().map(|sheet| sheet.max_hp), Some(400));
        assert_eq!(before.1, 333);
        assert!(live.rehome_entity(boss, A, B));
        step(&mut live, 2);

        let cell = way.happen(&mut live, boss);
        assert_eq!(seen(&mut live, cell, boss), before, "{way:?}");
        let mut loaded = load_cells(&save(&mut live), level);
        assert_eq!(seen(&mut loaded, cell, boss), before, "{way:?}, loaded");

        let player = avatar(&mut live, Seat(0));
        for universe in [&mut live, &mut loaded] {
            assert_eq!(universe.rehome_entity(player, A, cell), cell != A);
        }
        let mut input = TickInput::default();
        input.insert(Seat(0), Command::default());
        let beats_before = beats(&live);
        let now = live.campaign().clock.tick;
        for tick in now + 1..=now + 500 {
            let hashes = [&mut live, &mut loaded].map(|one| {
                one.step(tick, &input, 33, StepReason::Authority)
                    .universe_hash()
            });
            assert_eq!(hashes[0], hashes[1], "{way:?}, tick {tick}");
        }
        assert!(beats(&live) > beats_before, "{way:?}: no script of it runs");
    }
}

/// How many bytes the visitors of each cell take.
fn sizes(universe: &Universe) -> [usize; 2] {
    [A, B].map(|cell| sent(universe, cell).encode().len())
}

/// A character of the module and one that play made go to and fro 200 times. No
/// list grows. When both are home again, no cell has a byte about visitors.
#[test]
fn going_to_and_fro_leaves_nothing() {
    let (mut universe, boss) = with_boss();
    let bytes = |universe: &mut Universe| {
        let parts = universe.checkpoint_cell(B).expect("active cell");
        (parts.snapshot_bytes, parts.cell_scripts_bytes)
    };
    let made = |universe: &mut Universe| [A, B].map(|cell| snapshot(universe, cell).spawned.len());
    let untouched = bytes(&mut universe);
    assert_eq!(sizes(&universe), [0, 0]);

    let walker = commoner(&mut universe, A);
    let mut first = None;
    for round in 0..200 {
        for who in [boss, walker] {
            assert!(universe.rehome_entity(who, A, B));
        }
        let away = (sizes(&universe), made(&mut universe));
        assert_eq!(*first.get_or_insert(away), away, "round {round}");
        for who in [walker, boss] {
            assert!(universe.rehome_entity(who, B, A));
        }
        assert_eq!(made(&mut universe), [1, 0], "round {round}");
    }
    assert_eq!(bytes(&mut universe), untouched);
    // The walker counts as a visitor of A, because no template of A made it.
    let here = sent(&universe, A).here;
    assert_eq!(
        here.iter().map(|one| one.who).collect::<Vec<_>>(),
        [Some(walker)]
    );
}

/// The number of a visitor who is gone is free from the next tick of its cell
/// on, and the next visitor gets it. A universe that was loaded before that tick
/// ends the same.
#[test]
fn the_numbers_of_the_gone_are_used_again() {
    let (mut universe, _) = with_boss();
    let walkers = [(); 3].map(|()| commoner(&mut universe, A));
    for walker in walkers {
        assert!(universe.rehome_entity(walker, A, B));
    }
    let first = sent(&universe, B).here[0].number;
    let head = save(&mut universe);
    let [one, two, three] = walkers.map(Some);
    let cases: [(&[usize], &[_], u32); 4] = [
        (&[1], &[one, None, three], 1),
        (&[2], &[one, two], 2),
        (&[1, 2], &[one], 1),
        (&[0, 1, 2], &[], 0),
    ];
    for (gone, left, next) in cases {
        let mut live = load_cells(&head, level);
        edit(&mut live, B, |cell| {
            let is_gone = |id| gone.iter().any(|&at| walkers[at] == id);
            cell.entities.retain(|entity| !is_gone(entity.id));
        });
        let mut loaded = load_cells(&save(&mut live), level);
        let hashes = [&mut live, &mut loaded].map(|one| step(one, 2).universe_hash());
        assert_eq!(hashes[0], hashes[1], "{gone:?}");
        for universe in [&mut live, &mut loaded] {
            let who: Vec<_> = sent(universe, B).here.iter().map(|one| one.who).collect();
            assert_eq!(who, left, "{gone:?}");
            let guest = commoner(universe, B);
            let visitors = sent(universe, B).here;
            let guest = visitors.iter().find(|one| one.who == Some(guest));
            let number = guest.expect("it is a visitor").number;
            assert_eq!(number, first + next, "{gone:?}");
        }
    }
}

/// A client has the level of a cell and its snapshots. The boss comes and goes,
/// and a walker gets its number. The client's world knows each time who has the
/// number, also when it goes back to an older snapshot.
#[test]
fn a_client_knows_visitors_from_snapshots() {
    let (mut universe, boss) = with_boss();
    let walker = commoner(&mut universe, A);
    let ground = level(B);
    let mut told = vec![(snapshot(&mut universe, B), None)];
    let moves = [
        (boss, A, Some(boss)),
        (boss, B, None),
        (walker, A, Some(walker)),
    ];
    for (tick, (who, from, visitor)) in (2..).zip(moves) {
        let to = if from == A { B } else { A };
        assert!(universe.rehome_entity(who, from, to));
        step(&mut universe, tick);
        told.push((snapshot(&mut universe, B), visitor));
    }
    let number = |at: usize| told[at].0.visitors.here[0].number;
    assert_eq!(number(1), number(3));

    let mut client = SimWorld::from_snapshot(&told[0].0, ground.clone()).expect("a world");
    let tag = |world: &Snapshot, who| {
        let entity = world.get(who).expect("it is in the cell");
        let table = Instances::in_snapshot(&ground, world);
        table.of_entity(entity).map(|facts| facts.tag.clone())
    };
    let tags =
        [(boss, A), (walker, B)].map(|(who, cell)| (who, universe.cell_instance_tag(cell, who)));
    for from in 0..told.len() {
        for (to, (snapshot, visitor)) in told.iter().enumerate() {
            for next in [&told[from].0, snapshot] {
                client.restore_from(next, &ground).expect("it restores");
            }
            let now = client.snapshot();
            assert_eq!(now, *snapshot, "from {from} to {to}");
            for (who, known) in tags.iter().filter(|(who, _)| Some(*who) == *visitor) {
                assert_eq!(tag(&now, *who), *known, "from {from} to {to}");
            }
        }
    }

    let mut bare = told[1].0.clone();
    bare.visitors = Arc::default();
    assert_eq!(tag(&bare, boss), None, "nobody told the client who it is");
}

/// A cell takes [`MAX_VISITORS`] from other cells. The next one stays where it
/// is, until one of them leaves.
#[test]
fn a_cell_has_a_limit_for_visitors() {
    let (mut universe, boss) = with_boss();
    let walker = commoner(&mut universe, A);
    let guests: Vec<SimId> = (0..MAX_VISITORS)
        .map(|_| commoner(&mut universe, B))
        .collect();
    assert_eq!(sent(&universe, B).here.len(), MAX_VISITORS);
    assert!(!universe.rehome_entity(walker, A, B));
    let more = universe.spawn_npc_in_cell(B, "COMMONER", "n_common", [8.0; 3], 500, 1);
    assert_eq!(more, None);
    assert!(snapshot(&mut universe, A).get(walker).is_some());
    assert!(universe.rehome_entity(guests[7], B, A));
    assert!(universe.rehome_entity(walker, A, B));
    // Another number waits for the boss in its own cell.
    assert!(!universe.rehome_entity(boss, A, B));
}

/// Broken bytes of visitors are an error, and so are visitors of another cell.
#[test]
fn broken_visitors_are_refused() {
    let (mut universe, boss) = with_boss();
    let walker = commoner(&mut universe, A);
    for who in [boss, walker] {
        assert!(universe.rehome_entity(who, A, B));
    }
    let good = sent(&universe, B);
    let bytes = good.encode();
    for cut in 1..bytes.len() {
        assert!(Visitors::decode(&bytes[..cut]).is_err(), "{cut} bytes");
    }
    assert!(Visitors::decode(&[bytes.clone(), vec![0]].concat()).is_err());

    let visitor = |number| Visitor {
        number,
        who: None,
        facts: None,
    };
    let many = 0..=MAX_VISITORS as u32;
    let cases = [
        ("too many", many.map(visitor).collect::<Vec<_>>()),
        ("a wrong order", vec![visitor(2), visitor(1)]),
        ("a number twice", vec![visitor(1), visitor(1)]),
    ];
    for (name, here) in cases {
        let visitors = Visitors {
            here,
            away: Vec::new(),
        };
        let read = Visitors::decode(&visitors.encode());
        assert!(read.is_err(), "{name}");
        assert_eq!(
            matches!(read, Err(DecodeError::Limit { .. })),
            name == "too many"
        );
    }

    let there = snapshot(&mut universe, B);
    let home = snapshot(&mut universe, A);
    let fits = |cell, snapshot, visitors: &Visitors| {
        Instances::with_visitors(&level(cell), snapshot, visitors).is_some()
    };
    assert!(fits(B, &there, &good));
    assert!(!fits(A, &home, &good), "the visitors of another cell");
    let mut twice = good.clone();
    twice.here[1].who = twice.here[0].who;
    assert!(!fits(B, &there, &twice), "one visitor has two numbers");
    let mut other = good.clone();
    other.here[0].who = Some(SimId(77_777));
    assert!(!fits(B, &there, &other), "somebody else has the number");
}
