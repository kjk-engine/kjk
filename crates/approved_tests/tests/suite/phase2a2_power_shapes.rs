//! A mod's power shapes (`docs/MODS.md`, `powers/*.toml`), with no game
//! data: the table of shapes, the order among rows of the same shape, the
//! engine's tests that name a first-party row, the codex's entry for a mod
//! power, what `kjk mod check` says of power files, and the sim's checks on
//! the proving ground.

use sim::combat::choose::{self, SpellFacts};
use sim::combat::force::{self, Power, SHAPE_NAMES, Shapes};
use sim::combat::mod_powers::{self, Declared, Defined};
use sim::combat::sheet::Powers;
use sim::combat::spells::{
    FORCE_POWER_DEATH_FIELD, FORCE_POWER_DRAIN_LIFE, FORCE_POWER_FORCE_PUSH,
    FORCE_POWER_FORCE_WAVE, FORCE_POWER_HEAL, FORCE_POWER_LIGHTNING,
};

/// A mod's own rows: the first two rows past KOTOR 2's own rows.
const MOD_ROW: u16 = rules::rows::spells::K2_ROWS;
const SECOND_ROW: u16 = MOD_ROW + 1;

/// The power a row casts as and the level it casts at, if any.
type Shape = Option<(Power, u8)>;

/// The rows `rows` as known powers.
fn knowing(rows: &[u16]) -> Powers {
    rows.iter()
        .fold(Powers::default(), |powers, row| powers.with(*row))
}

/// The rows a set lists are the rows it has, lowest first, and the best row
/// of a power is the one a search of every row of the table finds. Each case
/// is the rows a character knows. They cover both ends of the set's words
/// and the two chains that share a button (proposed and approved
/// 2026-12-22).
#[test]
fn a_set_lists_the_rows_it_has() {
    approved_tests::init_stage_plugins();
    let every: Vec<u16> = (0..Powers::ROWS).collect();
    let cases: [(&str, Vec<u16>); 5] = [
        ("no rows", Vec::new()),
        ("the ends of the words", vec![0, 63, 64, 127, 128, 511]),
        (
            "a few powers",
            vec![
                FORCE_POWER_LIGHTNING,
                FORCE_POWER_DRAIN_LIFE,
                FORCE_POWER_DEATH_FIELD,
                FORCE_POWER_FORCE_PUSH,
                FORCE_POWER_FORCE_WAVE,
            ],
        ),
        ("a row past the end is dropped", vec![7, Powers::ROWS]),
        ("every row", every.clone()),
    ];
    let shapes = Shapes::from_rows(vec![(MOD_ROW, Power::Lightning, 3)]);
    for (what, rows) in cases {
        let known = knowing(&rows);
        let had: Vec<u16> = (every.iter().copied())
            .filter(|row| known.has(*row))
            .collect();
        assert_eq!(known.rows().collect::<Vec<_>>(), had, "{what}");
        for power in [Power::Lightning, Power::Drain, Power::Push, Power::Pull] {
            let chain = if power == Power::Pull {
                Power::Push
            } else {
                power
            };
            let want = (had.iter())
                .filter_map(|&row| shapes.of_row(row).map(|(cast, level)| (row, cast, level)))
                .filter(|(_, cast, _)| *cast == chain)
                .max_by_key(|(.., level)| *level)
                .map(|(row, _, level)| (row, level));
            assert_eq!(
                force::best(&known, power, &shapes),
                want,
                "{what}, {power:?}"
            );
        }
    }
}

/// Every check of a probe group passes, and the group has `count` checks.
fn passes(group: &str, checks: &sim::probe::Checks, count: usize) {
    let failed: Vec<String> = checks
        .iter()
        .filter_map(|(name, result)| result.as_ref().err().map(|why| format!("{name}: {why}")))
        .collect();
    assert!(failed.is_empty(), "{group}: {failed:#?}");
    assert_eq!(checks.len(), count, "{group} has {} checks", checks.len());
}

/// The sim's checks of a mod's power shapes on the proving ground
/// (`kjk sim probes --only "power shapes"`). A channel keeps the row it
/// started with, and a creature's script leaves a shaped mod row to the
/// engine's chooser. A power hook runs once when a channel of a shaped mod
/// row with no impact script starts, and never for Force Lightning.
#[test]
fn power_shapes_on_the_proving_ground() {
    approved_tests::init_stage_plugins();
    passes(
        "power shapes",
        &sim_probes::force_probes::shapes::probes(),
        4,
    );
}

/// A push in the script of a cast (`EffectForcePushed`) moves its target
/// only in a power that a mod added and that does not cast as Force Push.
/// Jedi Academy's rules push in every other case, and also for a grenade
/// from a mod.
#[test]
fn whose_push_moves_the_target() {
    use script_ncs::vm::ObjectId;
    use sim::script::Cast;
    let shapes = Shapes::from_rows([(MOD_ROW, Power::Push, 1), (SECOND_ROW, Power::Grip, 1)]);
    let last_own = MOD_ROW - 1;
    for (what, row, from_item, moves) in [
        ("a mod's power without a shape", SECOND_ROW + 1, false, true),
        ("a mod's power that grips", SECOND_ROW, false, true),
        (
            "a mod's power that casts as Force Push",
            MOD_ROW,
            false,
            false,
        ),
        ("a grenade from a mod", SECOND_ROW + 1, true, false),
        ("Force Push", FORCE_POWER_FORCE_PUSH, false, false),
        ("the last row of KOTOR 2", last_own, false, false),
    ] {
        let cast = Cast {
            caster: ObjectId(1),
            row,
            target: ObjectId(2),
            at: [0.0; 3],
            caught: Vec::new(),
            rolled: Vec::new(),
            from_item,
            area_effect: None,
            delivery: sim::script::CastDelivery::RealTime,
        };
        assert_eq!(cast.script_pushes(&shapes), moves, "{what}");
    }
}

/// The table of shapes (`Shapes::from_rows`). Each case is the entries a
/// profile's mods declare in load order, a row, and the shape that row
/// casts as.
#[test]
fn shape_table() {
    approved_tests::init_stage_plugins();
    let lightning = (MOD_ROW, Power::Lightning, 2);
    type Entries = Vec<(u16, Power, u8)>;
    let cases: [(&str, Entries, u16, Shape); 7] = [
        (
            "one entry",
            vec![lightning],
            MOD_ROW,
            Some((Power::Lightning, 2)),
        ),
        (
            "a later entry for the row replaces an earlier one",
            vec![lightning, (MOD_ROW, Power::Drain, 3)],
            MOD_ROW,
            Some((Power::Drain, 3)),
        ),
        ("a row with no entry", vec![lightning], SECOND_ROW, None),
        (
            "a first-party row keeps its own shape",
            vec![(FORCE_POWER_LIGHTNING, Power::Drain, 1)],
            FORCE_POWER_LIGHTNING,
            Some((Power::Lightning, 2)),
        ),
        (
            "level 0 is left out",
            vec![(MOD_ROW, Power::Grip, 0)],
            MOD_ROW,
            None,
        ),
        (
            "level 4 is left out",
            vec![(MOD_ROW, Power::Grip, 4)],
            MOD_ROW,
            None,
        ),
        (
            "a refused shape is left out",
            vec![(MOD_ROW, Power::Stun, 1)],
            MOD_ROW,
            None,
        ),
    ];
    for (what, rows, row, want) in cases {
        let shapes = Shapes::from_rows(rows);
        assert_eq!(shapes.of_row(row), want, "{what}");
        assert!(
            shapes.rows().windows(2).all(|pair| pair[0].0 < pair[1].0),
            "{what}: the table is sorted by row, one entry for each"
        );
    }
    assert_eq!(Shapes::none().of_mod_row(MOD_ROW), None);
}

/// The table of shapes from the entries of the mods' power files
/// (`Shapes::declared`), by label. The label of a row is matched without
/// regard to case. An entry whose label names no row, or whose shape the
/// engine does not know, is left out.
#[test]
fn declared_shapes() {
    approved_tests::init_stage_plugins();
    let row_of = |label: &str| match label.to_ascii_uppercase().as_str() {
        "STORM_BOLT" => Some(MOD_ROW),
        "SECOND_BOLT" => Some(SECOND_ROW),
        "FORCE_POWER_LIGHTNING" => Some(FORCE_POWER_LIGHTNING),
        _ => None,
    };
    let cases: [(&str, &str, &str, u16, Shape); 5] = [
        (
            "a known label",
            "STORM_BOLT",
            "lightning",
            MOD_ROW,
            Some((Power::Lightning, 2)),
        ),
        (
            "a label in lower case",
            "second_bolt",
            "drain",
            SECOND_ROW,
            Some((Power::Drain, 2)),
        ),
        (
            "a label that names no row",
            "NO_SUCH_ROW",
            "lightning",
            MOD_ROW,
            None,
        ),
        ("an unknown shape", "STORM_BOLT", "thunder", MOD_ROW, None),
        (
            "a first-party row",
            "FORCE_POWER_LIGHTNING",
            "drain",
            FORCE_POWER_LIGHTNING,
            Some((Power::Lightning, 2)),
        ),
    ];
    for (what, label, shape, row, want) in cases {
        let shapes = Shapes::declared([(label, shape, 2)], row_of);
        assert_eq!(shapes.of_row(row), want, "{what}");
    }
}

/// The codex (`session::codex`) shows a mod's row with a shape as the
/// power it casts as, and tags it as a Force power. A mod's row with no
/// shape, no menu and no impact script is no Force power.
#[test]
fn codex_shows_mod_powers() {
    approved_tests::init_stage_plugins();
    struct Profile(Vec<u8>);
    impl asset_odyssey::module::Source for Profile {
        fn read(&self, resref: &str, restype: fmt_odyssey::ResType) -> Option<Vec<u8>> {
            (resref == "spells" && restype == fmt_odyssey::ResType::TWO_DA).then(|| self.0.clone())
        }
        fn exists(&self, resref: &str, restype: fmt_odyssey::ResType) -> bool {
            self.read(resref, restype).is_some()
        }
        fn power_shapes(&self) -> Vec<(String, String, u8)> {
            vec![("storm_bolt".into(), "lightning".into(), 2)]
        }
    }
    let labels = |row: u16| match row {
        MOD_ROW => "STORM_BOLT",
        SECOND_ROW => "PLAIN_ROW",
        _ => "",
    };
    let rows = 0..=SECOND_ROW;
    let table = fmt_odyssey::twoda::TwoDa {
        columns: vec![b"label".to_vec()],
        row_labels: rows
            .clone()
            .map(|row| row.to_string().into_bytes())
            .collect(),
        cells: rows
            .map(|row| vec![labels(row).as_bytes().to_vec()])
            .collect(),
        column_separator: b'\t',
        row_separator: b'\t',
    };
    let codex = session::codex::codex(&Profile(table.write()));
    let cases = [
        (MOD_ROW, Some(("Lightning".to_string(), 2)), true),
        (SECOND_ROW, None, false),
    ];
    for (row, delivered, force) in cases {
        let spell = codex
            .spells
            .iter()
            .find(|spell| spell.row.row == row)
            .unwrap_or_else(|| panic!("row {row} is in the codex"));
        assert_eq!(spell.delivered, delivered, "row {row}");
        let tagged = spell.row.tags.iter().any(|tag| tag == "kind:force");
        assert_eq!(tagged, force, "row {row}: {:?}", spell.row.tags);
    }
}

/// A mod row may take each shape that `force::refusal` does not refuse,
/// and no other. Of the 17 shape names, 6 are refused: pull, stun, mind
/// trick, speed, protect and absorb.
#[test]
fn refused_shapes() {
    approved_tests::init_stage_plugins();
    let refused: Vec<&str> = SHAPE_NAMES
        .iter()
        .filter(|&&(name, power)| {
            assert_eq!(force::shape_named(name), Some(power), "{name}");
            let kept = Shapes::from_rows([(MOD_ROW, power, 1)]).of_mod_row(MOD_ROW);
            assert_eq!(kept.is_none(), force::refusal(power).is_some(), "{name}");
            kept.is_none()
        })
        .map(|&(name, _)| name)
        .collect();
    assert_eq!(
        refused,
        ["pull", "speed", "protect", "absorb", "mind_trick", "stun"]
    );
    assert!(force::refusal(Power::Scripted).is_some());
}

/// Of the rows of one power a character knows, `force::best` takes the
/// highest level, and of two rows at that level the higher row. A channel
/// started by the power's own button therefore runs the mod's row when the
/// character knows it and Force Lightning.
#[test]
fn best_row_of_a_power() {
    approved_tests::init_stage_plugins();
    let shapes = Shapes::from_rows([
        (MOD_ROW, Power::Lightning, 2),
        (SECOND_ROW, Power::Lightning, 1),
    ]);
    let cases = [
        (
            "Force Lightning alone",
            vec![FORCE_POWER_LIGHTNING],
            Some((FORCE_POWER_LIGHTNING, 2)),
        ),
        ("the mod's row alone", vec![MOD_ROW], Some((MOD_ROW, 2))),
        (
            "both at level 2",
            vec![FORCE_POWER_LIGHTNING, MOD_ROW],
            Some((MOD_ROW, 2)),
        ),
        (
            "a lower level only",
            vec![SECOND_ROW],
            Some((SECOND_ROW, 1)),
        ),
        ("none", vec![FORCE_POWER_HEAL], None),
    ];
    for (what, known, want) in cases {
        assert_eq!(
            force::best(&knowing(&known), Power::Lightning, &shapes),
            want,
            "{what}"
        );
    }
}

/// The engine's tests that name a first-party row count a mod's row of the
/// same shape. Force Push counts a mod row of push at level 1
/// (`Shapes::knows_as`). A throw is a row that casts as push
/// (`Shapes::is_throw`). A mod row of drain with no impact script heals its
/// caster, as Drain Life and Death Field do (`choose::heals_caster`).
#[test]
fn first_party_tests_count_mod_rows() {
    approved_tests::init_stage_plugins();
    let shapes = Shapes::from_rows([(MOD_ROW, Power::Push, 1), (SECOND_ROW, Power::Drain, 2)]);
    let none = Shapes::none();
    let knows = [
        ("Force Push", vec![FORCE_POWER_FORCE_PUSH], &shapes, true),
        ("the mod's push", vec![MOD_ROW], &shapes, true),
        (
            "the mod's push without its shape",
            vec![MOD_ROW],
            none,
            false,
        ),
        ("Force Wave", vec![FORCE_POWER_FORCE_WAVE], &shapes, false),
    ];
    for (what, known, shapes, want) in knows {
        let got = shapes.knows_as(&knowing(&known), FORCE_POWER_FORCE_PUSH);
        assert_eq!(got, want, "knows push: {what}");
    }
    let throws = [
        (FORCE_POWER_FORCE_PUSH, true),
        (FORCE_POWER_FORCE_WAVE, true),
        (MOD_ROW, true),
        (SECOND_ROW, false),
        (FORCE_POWER_LIGHTNING, false),
    ];
    for (row, want) in throws {
        assert_eq!(shapes.is_throw(row), want, "throw: row {row}");
    }
    let heals = [
        (FORCE_POWER_DRAIN_LIFE, true, true),
        (FORCE_POWER_DEATH_FIELD, true, true),
        (SECOND_ROW, false, true),
        (SECOND_ROW, true, false),
        (MOD_ROW, false, false),
    ];
    for (row, scripted, want) in heals {
        let got = choose::heals_caster(row, &shapes, scripted);
        assert_eq!(
            got, want,
            "heals the caster: row {row}, scripted {scripted}"
        );
    }
}

/// Whether a hostile who knows a row fights with the Force
/// (`choose::used_on_foes`). A mod's own row is read from its `spells.2da`
/// facts. A first-party row is read by its number, whatever its facts say.
#[test]
fn powers_used_on_foes() {
    approved_tests::init_stage_plugins();
    let damage = Some(SpellFacts {
        hostile: true,
        category: 0x0100,
    });
    let heal = Some(SpellFacts {
        hostile: false,
        category: 0x0001,
    });
    let unnamed = (0..MOD_ROW)
        .find(|row| {
            sim::combat::spells::NAMED
                .iter()
                .all(|(_, named)| named != row)
        })
        .expect("a row of KOTOR 2's table the engine does not name");
    let cases = [
        ("Force Lightning", FORCE_POWER_LIGHTNING, None, true),
        ("Heal", FORCE_POWER_HEAL, damage, false),
        ("a mod's damaging row", MOD_ROW, damage, true),
        ("a mod's healing row", MOD_ROW, heal, false),
        ("a mod's row with no facts", MOD_ROW, None, false),
        (
            "a first-party row the engine does not name",
            unnamed,
            damage,
            false,
        ),
    ];
    for (what, row, facts, want) in cases {
        assert_eq!(
            choose::used_on_foes(row, facts, &rules::DEFAULTS),
            want,
            "{what}"
        );
    }
}

/// What `kjk mod check` says of power files (`mod_powers::check`). Each
/// case is the game, the entries in load order, whether the profile's
/// `spells.2da` has a label no record defines, and the words of the error,
/// or of each warning.
#[test]
fn mod_check_of_power_files() {
    approved_tests::init_stage_plugins();
    fn entry(by: &'static str, label: &'static str, shape: &'static str) -> Declared<'static> {
        Declared {
            by,
            label,
            shape,
            level: 2,
        }
    }
    let storm = entry("storm-bolt", "STORM_BOLT", "lightning");
    let outcome = |ja: bool, entries: &[Declared], table: Defined| {
        mod_powers::check(ja, entries, &|label: &str| match label {
            "STORM_BOLT" => Defined::Yes,
            _ => table,
        })
    };
    type Case = (
        &'static str,
        bool,
        Vec<Declared<'static>>,
        Defined,
        Result<Vec<&'static str>, &'static str>,
    );
    let cases: [Case; 10] = [
        ("one entry", false, vec![storm], Defined::No, Ok(vec![])),
        (
            "Jedi Academy",
            true,
            vec![storm],
            Defined::No,
            Err("Jedi Academy (`ja`) mods do not support"),
        ),
        (
            "Jedi Academy with no entries",
            true,
            vec![],
            Defined::No,
            Ok(vec![]),
        ),
        (
            "an unknown shape",
            false,
            vec![entry("a", "STORM_BOLT", "thunder")],
            Defined::No,
            Err("unknown shape `thunder`"),
        ),
        (
            "a refused shape",
            false,
            vec![entry("a", "STORM_BOLT", "stun")],
            Defined::No,
            Err("cannot take the shape `stun`"),
        ),
        (
            "a first-party row with a shape",
            false,
            vec![entry("a", "FORCE_POWER_LIGHTNING", "drain")],
            Defined::No,
            Err("is a first-party row"),
        ),
        (
            "a label the profile's table lacks",
            false,
            vec![entry("a", "NO_SUCH_ROW", "lightning")],
            Defined::No,
            Err("has no such row"),
        ),
        (
            "a label a patcher layer or the game's table defines",
            false,
            vec![entry("a", "PATCHED_ROW", "lightning")],
            Defined::Yes,
            Ok(vec![]),
        ),
        (
            "a label the check cannot see",
            false,
            vec![entry("a", "UNSEEN_ROW", "lightning")],
            Defined::Unseen,
            Ok(vec![
                "Another mod, a patcher layer or the game's own table must define it",
            ]),
        ),
        (
            "three declarations of one label",
            false,
            vec![
                storm,
                entry("second", "storm_bolt", "drain"),
                entry("third", "STORM_BOLT", "grip"),
            ],
            Defined::No,
            Ok(vec![
                "power `STORM_BOLT` is declared by storm-bolt, by second and by third. The last declaration, by third, wins",
            ]),
        ),
    ];
    for (what, ja, entries, table, want) in cases {
        match (outcome(ja, &entries, table), want) {
            (Ok(warnings), Ok(words)) => {
                assert_eq!(warnings.len(), words.len(), "{what}: {warnings:?}");
                for (warning, words) in warnings.iter().zip(words) {
                    assert!(warning.contains(words), "{what}: {warning}");
                }
            }
            (Err(error), Err(words)) => assert!(error.contains(words), "{what}: {error}"),
            (got, _) => panic!("{what}: {got:?}"),
        }
    }
}
