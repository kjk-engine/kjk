//! The probes of `traps` (`kjk sim probes`; the approved test
//! `traps_lifecycle`).

use super::{Laid, Outcome, TrapRow, best_kit, blast_strength, blastable, blasts, lock_kit};

fn check(ok: bool, what: String) -> Result<String, String> {
    if ok { Ok(what) } else { Err(what) }
}

/// `traps.2da` row 3 as K1 has it (TRAP_FRAGMENTATION_MINE_MINOR).
fn frag_minor() -> TrapRow {
    TrapRow {
        label: "TRAP_FRAGMENTATION_MINE_MINOR".into(),
        script: "k_trp_generic".into(),
        set_dc: 15,
        detect_mod: 20,
        disarm_mod: 20,
        name: 1281,
        kit: "g_i_trapkit004".into(),
        model: "v_mnfrag".into(),
        sound: "cb_gr_fragment".into(),
    }
}

/// A layer that can set every kit.
const ALL: Option<i16> = Some(i16::MAX);

/// A made-up `traps.2da` shaped like K1's. Four mine types each have three
/// tiers, whose `setdc` values are `tiers`. Two rows without a kit follow.
fn three_tiers(tiers: [u8; 3]) -> Vec<TrapRow> {
    let kit = |set_dc: u8, kit: String| TrapRow {
        set_dc,
        kit,
        ..TrapRow::default()
    };
    let mut rows: Vec<TrapRow> = (0..12)
        .map(|row| kit(tiers[row % 3], format!("kit{row}")))
        .collect();
    rows.extend([kit(100, String::new()), kit(100, String::new())]);
    rows
}

/// A made-up `traps.2da` shaped like TSL's. It starts as `three_tiers`, and
/// rows 14 to 26 follow. Rows 14 to 16 are a fifth type's three tiers.
/// Rows 17 to 26 add a stronger and a strongest tier to each of the five
/// types, in turn.
fn five_tiers() -> Vec<TrapRow> {
    let mut rows = three_tiers([11, 16, 26]);
    let more = [11, 16, 26].into_iter().chain([21, 31].repeat(5));
    rows.extend(more.enumerate().map(|(at, set_dc)| TrapRow {
        set_dc,
        kit: format!("kit{}", 14 + at),
        ..TrapRow::default()
    }));
    rows
}

/// The kit a lay picks. In a table shaped like K1's, the pick is the same
/// as the old rule's for every set of rows. The old rule kept only rows 0
/// to 11 and chose the deadliest tier of three, then the later row. In a
/// table shaped like TSL's, every row from 14 to 26 is a kit. The highest
/// `setdc` wins there, then the later row.
fn best_kits() -> Vec<(&'static str, Result<String, String>)> {
    let (k1, tsl) = (three_tiers([12, 18, 24]), five_tiers());
    let old_rule = |rows: &[u8]| {
        rows.iter()
            .copied()
            .filter(|row| *row < 12)
            .max_by_key(|row| (row % 3, *row))
    };
    let k1_differs = (0u32..1 << k1.len())
        .map(|mask| {
            (0..k1.len() as u8)
                .filter(|row| mask & 1 << row != 0)
                .collect::<Vec<u8>>()
        })
        .find(|rows| best_kit(&k1, rows.iter().copied(), ALL) != old_rule(rows));
    let tsl_alone: Vec<(u8, Option<u8>)> = (12..27)
        .map(|row| (row, best_kit(&tsl, [row], ALL)))
        .collect();
    let alone_ok = tsl_alone
        .iter()
        .all(|&(row, best)| best == (row >= 14).then_some(row));
    let sonic = best_kit(&tsl, [14, 16], ALL);
    let deadly_over_strong = best_kit(&tsl, [25, 5], ALL);
    let tie = best_kit(&tsl, [16, 2], ALL);
    let every = best_kit(&tsl, 0..27, ALL);
    // Demolitions 4 out of combat, with the roll `interaction.checks.taken`
    // gives, sets the minor fifth-type kit (11) and not the deadly one
    // (26). With no Demolitions the deadliest is kept. Demolitions 3 with
    // the ranks of `traps.lay.ranks_for_bonus` gains `traps.lay.ranks_bonus`.
    let reach = super::lay_reach(4, 4, false);
    let settable = best_kit(&tsl, [14, 16], Some(reach));
    let unsettable = (
        best_kit(&tsl, [16], Some(reach)),
        best_kit(&tsl, [14, 16], None),
    );
    let reaches = (
        reach,
        super::lay_reach(4, 4, true),
        super::lay_reach(3, 5, false),
    );
    vec![
        (
            "best_kit_settable",
            check(
                settable == Some(14) && unsettable == (Some(16), Some(16)),
                format!("{settable:?} {unsettable:?}"),
            ),
        ),
        (
            "lay_reach",
            check(reaches == (24, 24, 25), format!("{reaches:?}")),
        ),
        (
            "best_kit_k1_unchanged",
            check(
                k1_differs.is_none(),
                format!("first differing rows {k1_differs:?}"),
            ),
        ),
        (
            "best_kit_tsl_new_rows",
            check(alone_ok, format!("{tsl_alone:?}")),
        ),
        (
            "best_kit_tsl_sonic",
            check(
                sonic == Some(16),
                format!("minor and deadly sonic: {sonic:?}"),
            ),
        ),
        (
            "best_kit_tsl_by_setdc",
            check(
                deadly_over_strong == Some(5) && tie == Some(16) && every == Some(26),
                format!("{deadly_over_strong:?} {tie:?} {every:?}"),
            ),
        ),
        ("chosen_kit", chosen_kits(&tsl)),
    ]
}

/// A case of `chosen_kit`: its name, the rows of the kits the party
/// carries, the layer's reach, the row picked, and the row laid.
type Chosen = (
    &'static str,
    &'static [u8],
    Option<i16>,
    Option<u8>,
    Option<u8>,
);

/// The kit a lay sets once the player may pick one (#1184). A picked kit
/// the party carries is laid, even one the layer cannot set, as both
/// games' mine menu allows. With no pick, a pick the party carries no kit
/// of, or a picked row that is not a kit, the lay sets the best kit, as
/// before. Rows 0, 15 and 16 of the TSL-shaped table are set against 11, 16
/// and 26, so a layer that reaches 20 sets row 15 when it picks nothing.
fn chosen_kits(tsl: &[TrapRow]) -> Result<String, String> {
    let cases: [Chosen; 6] = [
        ("no pick", &[0, 15, 16], ALL, None, Some(16)),
        ("a carried kit", &[0, 15, 16], ALL, Some(0), Some(0)),
        (
            "a kit the layer cannot set",
            &[0, 15, 16],
            Some(20),
            Some(16),
            Some(16),
        ),
        ("a kit not carried", &[0, 15], ALL, Some(16), Some(15)),
        ("a row that is not a kit", &[12, 0], ALL, Some(12), Some(0)),
        ("no kit carried", &[], ALL, Some(0), None),
    ];
    let wrong: Vec<String> = cases
        .iter()
        .filter_map(|&(name, rows, reach, picked, want)| {
            let laid = super::chosen_kit(tsl, rows.iter().copied(), reach, picked);
            (laid != want).then(|| format!("{name}: laid {laid:?}"))
        })
        .collect();
    check(
        wrong.is_empty(),
        format!("{} cases, wrong {wrong:?}", cases.len()),
    )
}

/// KOTOR's numbers at fixed rolls (the spec's appendix).
fn rules() -> Vec<(&'static str, Result<String, String>)> {
    use super::{detects, disarm, laid_row, laid_template, lay, recover, springs};
    let row = frag_minor();
    let laid = lay(3, 3, None, &row);
    let ranked = lay(3, 5, None, &row);
    let quirk = lay(-10, 0, Some(1), &row);
    let failed = lay(-1, 0, Some(10), &row);
    let best = best_kit(&three_tiers([12, 18, 24]), [0, 4, 3, 9], ALL);
    vec![
        // Awareness 4 + d10 6 + 10 = 20 meets DC 20; running loses 5.
        (
            "detect_meets_dc",
            check(detects(4, 6, false, 20), "4+6+10 vs 20".into()),
        ),
        (
            "detect_running",
            check(!detects(4, 6, true, 20), "4+6+10-5 vs 20".into()),
        ),
        // Out of combat it takes 20: 20 + 0 vs 20 is done.
        (
            "disarm_take_20",
            check(
                disarm(0, None, 20, false) == Outcome::Done,
                "20+0 vs 20".into(),
            ),
        ),
        // d20 3 + 2 = 5 vs 20: short by 15, more than 10: it springs.
        (
            "disarm_springs",
            check(
                disarm(2, Some(3), 20, false) == Outcome::Sprung,
                "3+2 vs 20".into(),
            ),
        ),
        // d20 9 + 2 = 11 vs 20: short by 9: just failed.
        (
            "disarm_fails",
            check(
                disarm(2, Some(9), 20, false) == Outcome::Failed,
                "9+2 vs 20".into(),
            ),
        ),
        // A DC past 35 never yields, whatever the roll.
        (
            "disarm_hopeless",
            check(
                disarm(40, None, 36, false) == Outcome::Failed,
                "20+40 vs 36".into(),
            ),
        ),
        // The party's own mine yields to it.
        (
            "disarm_own",
            check(disarm(-5, Some(1), 60, true) == Outcome::Done, "own".into()),
        ),
        // DC 0 counts as 1.
        (
            "disarm_dc_zero",
            check(
                disarm(-19, None, 0, false) == Outcome::Done,
                "20-19 vs 1".into(),
            ),
        ),
        // Recovering asks 10 more: 25 vs 30 is short by 5 (no spring), 24
        // vs 30 by 6 (it springs).
        (
            "recover_fails",
            check(
                recover(5, None, 20, false) == Outcome::Failed,
                "25 vs 30".into(),
            ),
        ),
        (
            "recover_springs",
            check(
                recover(4, None, 20, false) == Outcome::Sprung,
                "24 vs 30".into(),
            ),
        ),
        (
            "recover_done",
            check(
                recover(10, None, 20, false) == Outcome::Done,
                "30 vs 30".into(),
            ),
        ),
        // Laying out of combat: 20 + 3 = 23 vs 15; the mine's DCs are its
        // row's mods plus the sum.
        (
            "lay_dcs",
            check(
                laid == (
                    23,
                    Some(Laid {
                        detect_dc: 43,
                        disarm_dc: 43,
                    }),
                ),
                format!("{laid:?}"),
            ),
        ),
        // Five base ranks add 2.
        (
            "lay_five_ranks",
            check(ranked.0 == 25, format!("{ranked:?}")),
        ),
        // In combat a d20 1 - 10 = -9 vs 15, short by 24: KOTOR lays it all
        // the same (Q-0142); short by 10 or less lays nothing.
        ("lay_quirk", check(quirk.1.is_some(), format!("{quirk:?}"))),
        (
            "lay_fails",
            check(failed.1.is_none(), format!("{failed:?}")),
        ),
        // Springing: hostile (10) yes; 11 no; the same faction no; immune
        // no.
        (
            "springs_hostile",
            check(springs(10, false, false), "10".into()),
        ),
        (
            "springs_not_neutral",
            check(!springs(11, false, false), "11".into()),
        ),
        (
            "springs_not_own",
            check(!springs(0, true, false), "same faction".into()),
        ),
        (
            "springs_not_immune",
            check(!springs(0, false, true), "immune".into()),
        ),
        ("best_kit", check(best == Some(4), format!("{best:?}"))),
        (
            "laid_template",
            check(
                laid_row(&laid_template(7)) == Some(7) && laid_row("g_t_trap004").is_none(),
                laid_template(7),
            ),
        ),
    ]
}

/// A mine laid in play is made from its row (`Level::template`): a
/// trigger with no outline of its own, the row's script, the row's trap;
/// a row the table lacks makes nothing.
fn facts() -> Vec<(&'static str, Result<String, String>)> {
    use crate::module::ObjectKind;
    let ground = crate::determinism::proving_ground();
    let Some(module) = ground.module() else {
        return vec![(
            "laid_template_facts",
            Err("the ground has no module".into()),
        )];
    };
    let mut data = (**module).clone();
    data.traps.resize(4, TrapRow::default());
    data.traps[3] = frag_minor();
    let level = ground.with_module(data);
    let made = level.template(ObjectKind::Trigger, &super::laid_template(3));
    let shaped = made.as_ref().is_some_and(|facts| {
        facts.kind == ObjectKind::Trigger
            && facts
                .trap
                .as_ref()
                .is_some_and(|trap| trap.row == 3 && trap.one_shot)
            && facts.geometry.is_empty()
            && facts.scripts == [("OnTrapTriggered".to_string(), "k_trp_generic".to_string())]
    });
    let unknown = level.template(ObjectKind::Trigger, &super::laid_template(9));
    vec![
        (
            "laid_template_facts",
            check(
                shaped,
                format!(
                    "{:?}",
                    made.map(|facts| (facts.trap.clone(), facts.scripts.clone()))
                ),
            ),
        ),
        (
            "laid_template_unknown_row",
            check(unknown.is_none(), "row 9 of 4".into()),
        ),
    ]
}

/// TSL's mines on locks, the rules: the exe's strength table, the blast's
/// sum on a door and on a placeable, the kit a player sets, and which
/// objects take one.
fn door_mines() -> Vec<(&'static str, Result<String, String>)> {
    let strengths = [3, 4, 5, 12, 20, 26, 27].map(blast_strength);
    let sums = [(0, 0, 1), (7, 3, 26), (-1, 0, 21)].map(|(d, s, dc)| blasts(d, s, dc, true));
    // A placeable's lock takes a twentieth of Demolitions, not a half.
    let placeable =
        [(19, 3, 23), (40, 0, 22), (40, 0, 23)].map(|(d, s, dc)| blasts(d, s, dc, false));
    let kits = [
        lock_kit(0, 30, true, [3, 4, 5, 20]),
        lock_kit(0, 1, true, [5, 3, 4]),
        lock_kit(0, 40, true, [3, 4]),
        lock_kit(0, 1, true, []),
        lock_kit(40, 29, true, [4, 5]),
        lock_kit(40, 29, false, [4, 5]),
    ];
    let object = |kind, not_blastable| {
        let mut facts = crate::module::ObjectData::unknown("lock", [0.0; 3], 0.0);
        facts.kind = kind;
        facts.toughness.not_blastable = not_blastable;
        facts
    };
    use crate::module::ObjectKind::{Creature, Door, Placeable};
    let takes = [
        (Door, false, true),
        (Placeable, false, true),
        (Door, false, false),
        (Placeable, true, true),
        (Creature, false, true),
    ]
    .map(|(kind, not_blastable, locked)| blastable(&object(kind, not_blastable), locked));
    // A lock's difficulty. KOTOR 1's lock (no class) and KOTOR 2's plain
    // class 4 use the DC written on the lock. Peragus's security door is
    // written 28 with class 2, which is 21. A modifier adds to it. Class 3
    // adds 7 and the player's level, here 10.
    let lock = |rated| crate::module::Lock {
        open_dc: 28,
        rated,
        ..crate::module::Lock::default()
    };
    let difficulties = [None, Some((4, 0)), Some((2, 0)), Some((0, 3)), Some((3, 0))]
        .map(|rated| lock(rated).difficulty(10));
    vec![
        (
            "lock_difficulty",
            check(
                difficulties == [28, 28, 21, 24, 38],
                format!("{difficulties:?}"),
            ),
        ),
        (
            "door_mine_strength",
            check(
                strengths == [0, 3, 9, 0, 12, 12, 0],
                format!("{strengths:?}"),
            ),
        ),
        (
            "door_mine_blast",
            check(
                sums == [(20, true), (26, true), (20, false)],
                format!("{sums:?}"),
            ),
        ),
        (
            "placeable_mine_blast",
            check(
                placeable == [(23, true), (22, true), (22, false)],
                format!("{placeable:?}"),
            ),
        ),
        (
            "door_mine_kit",
            check(
                kits == [Some(20), Some(3), Some(4), None, Some(4), Some(5)],
                format!("{kits:?}"),
            ),
        ),
        (
            "mine_lock_takes",
            check(
                takes == [true, true, false, false, false],
                format!("{takes:?}"),
            ),
        ),
    ]
}

/// Every check (see the module documentation).
/// Which mines a player's bolt sets off (`shootable`), one table of cases,
/// and the box a bolt meets of a mine (`shot_box`).
fn shooting_rules() -> Vec<(&'static str, Result<String, String>)> {
    use super::{SHOT_HEIGHT_M, SHOT_RADIUS_M, shootable, shot_box};
    use crate::snapshot::trap::{DISABLED, PARTY_SEES};
    let kit = frag_minor();
    let rock_fall = TrapRow {
        kit: String::new(),
        ..frag_minor()
    };
    // (name, bits, on a lock, own script, row, shootable)
    type Case<'a> = (
        &'static str,
        u8,
        bool,
        Option<&'a str>,
        Option<&'a TrapRow>,
        bool,
    );
    let cases: [Case; 11] = [
        ("shootable_found", PARTY_SEES, false, None, Some(&kit), true),
        (
            "shootable_empty_script",
            PARTY_SEES,
            false,
            Some(""),
            Some(&kit),
            true,
        ),
        (
            "shootable_default_script",
            PARTY_SEES,
            false,
            Some("default"),
            Some(&kit),
            true,
        ),
        (
            "shootable_row_script_named",
            PARTY_SEES,
            false,
            Some("K_TRP_GENERIC"),
            Some(&kit),
            true,
        ),
        ("shootable_not_unfound", 0, false, None, Some(&kit), false),
        (
            "shootable_not_disabled",
            PARTY_SEES | DISABLED,
            false,
            None,
            Some(&kit),
            false,
        ),
        (
            "shootable_not_on_lock",
            PARTY_SEES,
            true,
            None,
            Some(&kit),
            false,
        ),
        (
            "shootable_not_story_script",
            PARTY_SEES,
            false,
            Some("a_mine_setoff"),
            Some(&kit),
            false,
        ),
        (
            "shootable_not_rock_fall",
            PARTY_SEES,
            false,
            None,
            Some(&rock_fall),
            false,
        ),
        (
            "shootable_not_without_row",
            PARTY_SEES,
            false,
            None,
            None,
            false,
        ),
        (
            "shootable_not_disabled_unfound",
            DISABLED,
            false,
            None,
            Some(&kit),
            false,
        ),
    ];
    let mut all: Vec<_> = cases
        .into_iter()
        .map(|(name, bits, on_lock, script, row, want)| {
            let got = shootable(bits, on_lock, script, row);
            (
                name,
                check(
                    got == want,
                    format!("bits {bits}, on a lock {on_lock}, script {script:?}: {got}"),
                ),
            )
        })
        .collect();
    let (min, max) = shot_box([10.0, -2.0, 1.0]);
    let r = SHOT_RADIUS_M;
    all.push((
        "shot_box_over_middle",
        check(
            SHOT_RADIUS_M == 1.5
                && SHOT_HEIGHT_M == 0.9
                && min == [10.0 - r, -2.0 - r, 1.0]
                && max == [10.0 + r, -2.0 + r, 1.0 + SHOT_HEIGHT_M],
            format!("{min:?} to {max:?}"),
        ),
    ));
    all
}

pub fn probes() -> Vec<(&'static str, Result<String, String>)> {
    let mut all = rules();
    all.extend(best_kits());
    all.extend(shooting_rules());
    all.extend(door_mines());
    all.extend(facts());
    all.extend(crate::world::traps::probes::springing());
    all.extend(crate::world::traps::probes::trap_routines());
    all.extend(crate::world::traps::probes::skill_uses());
    all.extend(crate::world::traps::probes::choices());
    all.extend(crate::world::traps::probes::laying());
    all.extend(crate::world::traps::probes::led());
    all.extend(crate::world::traps::probes::immunities());
    all.extend(crate::world::traps::probes::lock_mines());
    all.extend(crate::world::traps::probes::experience());
    all.extend(crate::world::traps::probes::exploding());
    all.extend(crate::world::traps::probes::routines());
    all.extend(crate::world::traps::probes::races());
    all.extend(crate::world::traps::probes::shooting());
    all
}
