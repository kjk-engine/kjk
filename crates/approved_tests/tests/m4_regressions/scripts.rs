//! Scripts in the cells of a universe.

use collision::UNIT;
use fmt_odyssey::dlg::Dlg;
use fmt_odyssey::gff::GffStruct;
use script_ncs::vm::ObjectId;
use sim::combat::fighter::Fighter;
use sim::combat::sheet::{Sheet, factions};
use sim::inventory::{Held, ItemFacts};
use sim::module::{ModuleData, ObjectData, ObjectKind, Placement, Senses};
use sim::script::presentation::SUMMARY_CLOSED;
use sim::script::{FIRST_SCRIPTS_PER_STEP, Library};
use sim::{CellId, Kind, Level, Seat, Universe, WorldConfig, id_space};

use crate::{
    A, B, C, at_war, avatar, edit, library, move_over, origin, portal, run_script, scripted,
    snapshot, step, universe, with_module,
};

/// The number of the event that `signals` sends.
const EVENT: i32 = 7;

/// A module with a script that sends an event to its area. The area's
/// `OnUserDefined` adds the number of the event it hears to the global `HEARD`.
fn talkative() -> Level {
    let signals = format!("SignalEvent(GetArea(OBJECT_SELF), EventUserDefined({EVENT}));");
    let hears = r#"IncrementGlobalNumber("HEARD", GetUserDefinedEventNumber());"#;
    let library = scripted([("signals", &signals), ("hears", hears)]);
    let area_scripts = vec![("OnUserDefined".into(), "hears".into())];
    with_module(&approved_tests::proving_ground(), |module| {
        module.area_scripts = area_scripts;
    })
    .with_scripts(library)
}

fn signal(universe: &mut Universe, cell: CellId) {
    let area = ObjectId(id_space::area_object_id(CellId::ROOT));
    run_script(universe, cell, "signals", area);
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

/// How many creatures a crowd has.
const CROWD: usize = 20;

/// Places for a crowd in the half of the proving ground without the player.
fn hall() -> [[f32; 3]; CROWD] {
    std::array::from_fn(|n| {
        let [row, place] = [n / 5, n % 5].map(|n| n as f32);
        sim::determinism::ground_point(-6.5 + 1.2 * row, -4.0 + 2.0 * place, 0.0)
    })
}

/// `level` with a module of its own, the proving ground's with a creature at
/// each of `places`. The creatures have `script`, a hook and the name of the
/// script for it.
fn crowded(level: &Level, places: &[[f32; 3]], script: (&str, &str)) -> Level {
    let creature = |at: &[f32; 3]| {
        Placement::Own(ObjectData {
            kind: ObjectKind::Creature,
            sheet: Some(Sheet::commoner()),
            scripts: vec![(script.0.into(), script.1.into())],
            senses: Some(Senses {
                sight: 30.0,
                hearing: 30.0,
            }),
            ..ObjectData::unknown("guest", *at, 0.0)
        })
    };
    let ground = approved_tests::proving_ground();
    let mut module = ModuleData::clone(ground.module().expect("a module"));
    module.name = "crowd".into();
    module.placements.extend(places.iter().map(creature));
    module.module_scripts = vec![("Mod_OnModLoad".into(), "opens".into())];
    level.clone().with_module(module)
}

/// What the scripts have added to the global `name` so far.
fn global(universe: &Universe, name: &str) -> usize {
    let numbers = &universe.campaign().scripts.numbers;
    sim::script::global(numbers, name).map_or(0, |number| *number as usize)
}

/// A cell with a player runs the spawn scripts of all its creatures in its first
/// tick. A cell without players beside it runs a few in each tick. When a player
/// comes there, the others run in the next tick. The load script of the module,
/// the code that the spawn scripts defer, the actions that they queue and the
/// other events always run after all of them.
#[test]
fn a_cell_without_players_runs_a_few_first_scripts_in_each_tick() {
    const FEW: usize = FIRST_SCRIPTS_PER_STEP;
    let all_arrived = format!(r#"GetGlobalNumber("ARRIVED") == {CROWD}"#);
    // The journal entry of the first one makes a status message, after which
    // KOTOR II runs a script of its own.
    let arrives = format!(
        r#"IncrementGlobalNumber("ARRIVED", 1);
        AddJournalQuestEntry("crowd", 10, 0);
        DelayCommand(0.0, IncrementGlobalNumber("DEFERRED", {all_arrived}));
        ActionDoCommand(IncrementGlobalNumber("QUEUED", {all_arrived}));"#
    );
    let counts = |name: &str| format!(r#"IncrementGlobalNumber("{name}", {all_arrived});"#);
    let scripts = scripted([
        ("arrives", &arrives),
        ("opens", &counts("OPENED")),
        ("hears", &counts("HEARD")),
        (SUMMARY_CLOSED, ""),
    ]);
    let quiet = approved_tests::proving_ground().with_scripts(scripts);
    let full = crowded(&quiet, &hall(), ("ScriptSpawn", "arrives"));
    let area = ObjectId(id_space::area_object_id(CellId::ROOT));

    // The cells, the one with the crowd, whether the player goes there after the
    // first tick, and the spawn scripts that have run after each tick.
    let cases: [(&[CellId], CellId, bool, [usize; 3]); 4] = [
        (&[A], A, false, [CROWD; 3]),
        (&[A, B], A, false, [CROWD; 3]),
        (&[A, B], B, false, [FEW, 2 * FEW, CROWD]),
        (&[A, B], B, true, [FEW, CROWD, CROWD]),
    ];
    for (cells, new, comes, expected) in cases {
        let level = |cell| if cell == new { &full } else { &quiet };
        let levels: Vec<_> = (cells.iter())
            .map(|cell| (*cell, level(*cell).clone()))
            .collect();
        let mut universe = universe(&levels, 1);
        for _ in 0..CROWD {
            run_script(&mut universe, new, "hears", area);
        }
        for (tick, arrived) in (1..).zip(expected) {
            step(&mut universe, tick);
            let ran = ["ARRIVED", "DEFERRED", "QUEUED", "HEARD", "OPENED"];
            let ran = ran.map(|name| global(&universe, name));
            let all = if arrived == CROWD { CROWD } else { 0 };
            assert_eq!(
                ran,
                [arrived, all, all, all, all.min(1)],
                "{new:?} of {cells:?}, player comes: {comes}, tick {tick}"
            );
            if comes && tick == 1 {
                let player = avatar(&mut universe, Seat(0));
                move_over(&mut universe, player, A, B);
            }
        }
    }
}

/// The creatures of a new cell without players look around one after the other,
/// so their notice scripts do not all run in one tick. Each of them still
/// notices the same creatures as in a cell with a player.
#[test]
fn creatures_of_a_new_cell_look_around_one_after_the_other() {
    let notices = r#"IncrementGlobalNumber("NOTICED", 1);"#;
    let quiet = approved_tests::proving_ground()
        .with_scripts(scripted([("notices", notices), ("opens", "")]));
    let crowd = &hall()[..5];
    let full = crowded(&quiet, crowd, ("ScriptOnNotice", "notices"));
    // How often a creature noticed another one, and how often at most in a tick.
    let noticed = |new: CellId| {
        let levels = [A, B].map(|cell| (cell, if cell == new { &full } else { &quiet }.clone()));
        let mut universe = universe(&levels, 1);
        let mut counts = vec![0];
        for tick in 1..=200 {
            step(&mut universe, tick);
            counts.push(global(&universe, "NOTICED"));
        }
        let most = counts.windows(2).map(|pair| pair[1] - pair[0]).max();
        (counts[200], most.expect("it ran"))
    };
    let (beside_a_player, at_once) = noticed(A);
    let (alone, most) = noticed(B);
    assert_eq!(at_once, beside_a_player, "all in the first tick");
    // Beside a player, each creature also sees and hears the player.
    assert_eq!(alone + 2 * crowd.len(), beside_a_player);
    assert!(most <= alone / 3, "{most} of {alone} in one tick");
}

/// A module with `library` in A and the level `there` in B, with an open doorway,
/// near which the player stands in A. `change` gets the last creature of B, which
/// stands at `x`.
fn at_a_doorway(
    library: &Library,
    there: &Level,
    x: f32,
    change: impl FnOnce(&mut Fighter),
) -> Universe {
    let ground = at_war(factions::HOSTILE_1);
    let module = ModuleData::clone(ground.module().expect("a module"));
    let here = (Level::arena().with_module(module)).with_scripts(library.clone());
    let mut universe = universe(&[(A, here), (B, there.clone())], 1);
    universe.add_portal(portal()).expect("the cells are there");
    let player = avatar(&mut universe, Seat(0));
    edit(&mut universe, A, |cell| {
        *origin(cell, player) = [60.0, 0.0, 40.0]
    });
    edit(&mut universe, B, |cell| {
        let last = (cell.entities.iter_mut().rev())
            .find_map(|entity| Some((entity.player.as_mut()?, entity.fighter.as_mut()?)));
        let (body, fighter) = last.expect("a creature");
        body.origin = [x, 0.0, 40.0];
        change(fighter);
    });
    universe
}

/// How many creatures are in A and in B.
fn creatures(universe: &mut Universe) -> [usize; 2] {
    [A, B].map(|cell| {
        (snapshot(universe, cell).entities.iter())
            .filter(|entity| matches!(entity.kind, Kind::Object(ObjectKind::Creature, _)))
            .count()
    })
}

/// A creature goes to the cell on the other side of an open doorway after its
/// spawn script has run, and not before. That is so for one that stands in the
/// doorway, and for one near it whose enemy stands on the other side.
#[test]
fn a_creature_goes_through_a_doorway_after_its_first_script() {
    let arrives = r#"IncrementGlobalNumber("ARRIVED", 1);"#;
    let scripts = scripted([("arrives", arrives), ("opens", "")]);
    let arena = Level::arena().with_scripts(scripts.clone());
    const FEW: usize = FIRST_SCRIPTS_PER_STEP;
    let places: [[f32; 3]; CROWD] = std::array::from_fn(|n| [3.0 + n as f32 / 4.0, 5.0, 1.0]);
    let full = crowded(&arena, &places, ("ScriptSpawn", "arrives"));
    // Its place along x, its faction, and the tick in which it goes. A fight is
    // looked for at the beginning of a tick, and a body in a doorway at the end.
    for (x, faction, goes) in [(-120.0, 0, 3), (-60.0, 1, 4)] {
        let mut universe = at_a_doorway(&scripts, &full, x, |fighter| {
            fighter.faction = Some(faction);
        });
        for (tick, arrived) in (1..).zip([FEW, 2 * FEW, CROWD, CROWD]) {
            step(&mut universe, tick);
            let gone = usize::from(tick >= goes);
            assert_eq!(
                (global(&universe, "ARRIVED"), creatures(&mut universe)),
                (arrived, [gone, CROWD - gone]),
                "tick {tick}, faction {faction}"
            );
        }
    }
}

/// A creature goes to another cell only when the module there has its scripts and
/// its conversation. Otherwise it stays, and its own scripts go on. A companion
/// goes with its leader in any case.
#[test]
fn a_creature_stays_where_its_scripts_are() {
    let [own, other] = [1, 100].map(|by| format!(r#"IncrementGlobalNumber("BEATS", {by});"#));
    let talk = Dlg::read(&GffStruct {
        id: 0,
        fields: Vec::new(),
    });
    let home = scripted([("beats", &own), ("opens", "")]).with_dialogue("talk", talk.clone());
    let another = scripted([("beats", &other)]).with_dialogue("talk", talk.clone());
    let silent = scripted([("beats", &own)]);
    let empty = library().with_dialogue("talk", talk);
    let level = Level::arena().with_scripts(home.clone());
    let level = crowded(&level, &[[3.0, 5.0, 1.0]], ("ScriptHeartbeat", "beats"));
    let level = with_module(&level, |module| {
        let Some(Placement::Own(creature)) = module.placements.last_mut() else {
            panic!("the creature is the last");
        };
        creature.conversation = "talk".into();
    });
    // In the doorway, and near it with an enemy on the other side.
    let [inside, near] = [(-120.0, 0), (-60.0, 1)];
    for (name, there, leader, goes) in [
        ("the same", &home, None, true),
        ("no script", &empty, None, false),
        ("another version", &another, None, false),
        ("no conversation", &silent, None, false),
        ("no script", &empty, Some(Seat(0)), true),
    ] {
        for (x, faction) in [Some(inside), leader.is_none().then_some(near)]
            .into_iter()
            .flatten()
        {
            let case = format!("{name}, at {x}, leader {leader:?}");
            let mut universe = at_a_doorway(there, &level, x, |fighter| {
                fighter.faction = Some(faction);
                fighter.mind.leader = leader;
            });
            for tick in 1..=1_000 {
                step(&mut universe, tick);
                if tick == 4 {
                    let gone = usize::from(goes);
                    assert_eq!(creatures(&mut universe), [gone, 1 - gone], "{case}");
                }
            }
            let beats = global(&universe, "BEATS");
            assert_eq!(
                (1..100).contains(&beats),
                leader.is_none(),
                "{case}: {beats}"
            );
        }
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
