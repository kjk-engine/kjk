//! Phase G of the Classic KOTOR combat mode rework: K1 and TSL Force rules
//! (Part 7.2, F1 and F3–F8; Section 9.8).
//!
//! One table-driven suite with a row per rule and per game, covering:
//! - F3: Save DC with each Force Focus tier, Force Scream, no caster (14),
//!   and area effects (creator alive vs creator gone).
//! - F4: Force point cost for every alignment tenth, with and without
//!   Charisma modifier, for party members and enemies, in K1 and TSL.
//! - F5: Maximum Force points for a K1 player character with Soldier levels,
//!   a TSL Consular who becomes a Jedi Master (Dark mastery counted once),
//!   droids, and snapshot/party encoding round-trips.
//! - F1: Regeneration out of combat, in combat, and in stealth, for party
//!   members and enemies, with and without bonus FP, in Classic (`rules.kotor`)
//!   and real-time modes, plus TSL Niman, Force Affinity, Force Focus, and
//!   room Force ratings for light and dark characters.
//! - F6: Force resistance with two effects (non-stacking, cap 128), a power
//!   that cannot be resisted, an item power (`2 * innate - 1`), and an area
//!   effect.
//! - F8: Split Classic cast spending FP at the cast point, and spending
//!   nothing when the caster dies first or when the mode switches first.
//! - F9: A mod's row with a shape and no script does in Classic what the
//!   game's own power of that shape does.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use fmt_odyssey::ncs::{Const, Op};
use script_ncs::asm::Asm;
use script_ncs::catalog::Catalog;
use script_ncs::vm::ObjectId;
use sim::action::Action;
use sim::combat::effects::{LASTING_SLOTS, Lasting, Modifies};
use sim::combat::fighter::Life;
use sim::combat::force::{self, ForceState};
use sim::combat::sheet::{Ability, Rows, Sheet, Side, feats, flags, mastery};
use sim::hooks::{
    CombatStepCtx, CombatTickHook, HookKey, Hooks, ModHooks, ModeCaps, SimCmdStartCastPower,
    SimModeSpec, SimV7Host, ValidatedSimCmd, cast_flags, sim_cmd,
};
use sim::module::{ForceRules, ModuleData};
use sim::script::{
    AreaEffectCast, Cast, Character, FpRegeneration, K1ForceRegeneration, Library, Out, Report,
    State, Talent, Talents, Thing, View, run_due,
};
use sim::{
    Kind, Level, Seat, SimId, SimWorld, Snapshot, StepReason, TickInput, TickRate, WorldConfig,
    step,
};

/// Shipped `forceadjust.2da` table shared by K1 and TSL (alignment tenths 0..=10).
fn shipped_force_adjust() -> Vec<[f32; 2]> {
    vec![
        [1.75, 0.50], // 0..9
        [1.50, 0.70], // 10..19
        [1.50, 0.80], // 20..29
        [1.25, 0.85], // 30..39
        [1.25, 0.90], // 40..49
        [1.00, 1.00], // 50..59
        [0.90, 1.25], // 60..69
        [0.85, 1.25], // 70..79
        [0.80, 1.50], // 80..89
        [0.70, 1.50], // 90..99
        [0.50, 1.75], // 100
    ]
}

fn tsl_fp_table() -> FpRegeneration {
    FpRegeneration {
        time: 90.0,
        out_of_combat: 1.0,
        in_combat: 0.1,
        wis_bonus: 0.0,
    }
}

fn force_test_library(spells: Vec<Talent>, impacts: Vec<String>) -> Library {
    let nss = "\
// 0
int GetSpellSaveDC();
// 1
void SetGlobalNumber(string sIdentifier, int nValue);
// 2
object GetSpellTargetObject();
// 3
int ResistForce(object oSource, object oTarget);
// 4
int GetSpellId();
";
    let catalog = Catalog::parse(nss).expect("parse nwscript");

    // `dc_impact`: SetGlobalNumber("dc", GetSpellSaveDC());
    let mut dc_asm = Asm::default();
    dc_asm.op(Op::Action {
        routine: 0,
        args: 0,
    });
    dc_asm.op(Op::Const(Const::String(b"dc".to_vec())));
    dc_asm.op(Op::Action {
        routine: 1,
        args: 2,
    });
    dc_asm.op(Op::Retn);

    // `resist_impact`: SetGlobalNumber("res", ResistForce(OBJECT_SELF, GetSpellTargetObject()));
    let mut resist_asm = Asm::default();
    resist_asm.op(Op::Action {
        routine: 2,
        args: 0,
    });
    resist_asm.op(Op::Const(Const::Object(0)));
    resist_asm.op(Op::Action {
        routine: 3,
        args: 2,
    });
    resist_asm.op(Op::Const(Const::String(b"res".to_vec())));
    resist_asm.op(Op::Action {
        routine: 1,
        args: 2,
    });
    resist_asm.op(Op::Retn);

    // `row_impact`: SetGlobalNumber("row", GetSpellId());
    let mut row_asm = Asm::default();
    row_asm.op(Op::Action {
        routine: 4,
        args: 0,
    });
    row_asm.op(Op::Const(Const::String(b"row".to_vec())));
    row_asm.op(Op::Action {
        routine: 1,
        args: 2,
    });
    row_asm.op(Op::Retn);

    // `noop_impact`: Retn
    let mut noop_asm = Asm::default();
    noop_asm.op(Op::Retn);

    let scripts = BTreeMap::from([
        ("dc_impact".to_string(), dc_asm.build()),
        ("resist_impact".to_string(), resist_asm.build()),
        ("row_impact".to_string(), row_asm.build()),
        ("noop_impact".to_string(), noop_asm.build()),
    ]);
    Library::new(
        catalog,
        scripts,
        Talents {
            spells,
            impacts,
            ..Talents::default()
        },
    )
}

fn make_thing(id: u32, sheet: Sheet, lasting: Vec<Lasting>) -> Thing {
    let mut slots = [None; LASTING_SLOTS];
    for (slot, effect) in slots.iter_mut().zip(lasting) {
        *slot = Some(effect);
    }
    Thing {
        id: ObjectId(id),
        kind: None,
        index: None,
        facts: None,
        position: [0.0; 3],
        yaw: 0.0,
        hp: Some((i32::from(sheet.max_hp), i32::from(sheet.max_hp))),
        open: None,
        locked: None,
        sound: None,
        trap: 0,
        character: Some(Character {
            faction: sheet.faction,
            poisoned: None,
            race: sheet.race,
            level: sheet.level,
            party: false,
            driver: None,
            target: None,
            in_combat: false,
            fake_combat: false,
            stuck: false,
            bumped_stuck: false,
            arrived_beside: false,
            walking: false,
            airborne: false,
            held_still: false,
            struck: None,
            downed: false,
            debilitated: false,
            lying: false,
            grappled: false,
            fp: i32::from(sheet.force_points()) * 100,
            feats: sheet.feats,
            classes: [(0, 0); 2],
            gender: 0,
            subrace: 0,
            sheet,
            worn: sheet,
            hand: 0,
            absorbing: 0,
            lasting: slots,
            powers: sheet.powers,
            still: true,
            running: false,
            attacking: false,
            stealth: false,
            look: Default::default(),
            item_used_ms: 0,
            item_use: None,
            spawn_player_level: 0,
        }),
        persona: None,
        away: false,
    }
}

fn run_cast_global(
    lib: &Library,
    module: &ModuleData,
    things: &[Thing],
    cast: Cast,
    rng: &mut sim::rng::SimRng,
    global_name: &str,
) -> i32 {
    let instances = sim::instance::Instances::default();
    let intents = BTreeMap::new();
    let picks = BTreeMap::new();
    let leads = |_, _, _| true;
    let sees = |_, _| true;
    let floor = |_| Some(0.0);
    let spot = |_, b| b;
    let walks = |_, _| true;
    let view = View {
        things,
        thing_ids: &[],
        party: &[],
        seats: &[],
        module,
        instances: &instances,
        now_ms: 1000,
        intents: &intents,
        picks: &picks,
        requests: &[],
        in_combat: false,
        embattled: &[],
        chosen: &[],
        travels: &[],
        trips: &[],
        universe: &Default::default(),
        pazaak: &[],
        watches: &[],
        looting: 0,
        area_sound: Default::default(),
        fade: None,
        world_fade_in: Default::default(),
        leads: &leads,
        sees: &sees,
        floor: &floor,
        spot: &spot,
        walks: &walks,
        asks: &|_, _| None,
        minigame: None,
        held: false,
        combat_ai_replaced: false,
        delivery: sim::script::CastDelivery::RealTime,
        has_nav_links: false,
        cell_id: sim::CellId::ROOT,
        party_view: None,
        vehicles: &sim::script::vehicles::NoVehicles,
    };
    let mut state = State::default();
    let mut report = Report::default();
    let mut out = Out::default();
    run_due(lib, &mut state, &view, &[cast], rng, &mut report, &mut out);
    *state
        .numbers
        .get(global_name)
        .unwrap_or_else(|| panic!("script did not set global `{global_name}`"))
}

fn step_tick(world: &mut SimWorld, tick: u64, input: &TickInput) -> Snapshot {
    step(
        world,
        tick,
        input,
        TickRate::default().msec(tick),
        StepReason::Authority,
    )
}

// ============================================================================
// F3: Force Power Save DC (K1 & TSL table)
// ============================================================================

#[test]
fn f3_force_save_dc_k1_and_tsl_table() {
    approved_tests::init_stage_plugins();
    struct Row {
        label: &'static str,
        level: u8,
        wis: u8,
        cha: u8,
        focus_feats: &'static [u16],
        power_row: Option<u16>,
        expected_k1: i32,
        expected_tsl: i32,
    }

    let table = [
        Row {
            label: "no Force Focus, normal power",
            level: 10,
            wis: 14, // +2
            cha: 12, // +1
            focus_feats: &[],
            power_row: Some(35), // Force Push
            expected_k1: 5 + 10 + 2 + 1,
            expected_tsl: 5 + 10 + 2 + 1,
        },
        Row {
            label: "Force Focus I",
            level: 10,
            wis: 14,
            cha: 12,
            focus_feats: &[feats::FORCE_FOCUS[0]],
            power_row: Some(35),
            expected_k1: 5 + 10 + 2 + 1 + 1,
            expected_tsl: 5 + 10 + 2 + 1 + 2,
        },
        Row {
            label: "Advanced Force Focus (II)",
            level: 10,
            wis: 14,
            cha: 12,
            focus_feats: &[feats::FORCE_FOCUS[0], feats::FORCE_FOCUS[1]],
            power_row: Some(35),
            expected_k1: 5 + 10 + 2 + 1 + 2,
            expected_tsl: 5 + 10 + 2 + 1 + 3,
        },
        Row {
            label: "Force Focus Mastery (III)",
            level: 10,
            wis: 14,
            cha: 12,
            focus_feats: &feats::FORCE_FOCUS,
            power_row: Some(35),
            expected_k1: 5 + 10 + 2 + 1 + 4,
            expected_tsl: 5 + 10 + 2 + 1 + 4,
        },
        Row {
            label: "Force Scream (row 159)",
            level: 12,
            wis: 16, // +3
            cha: 14, // +2
            focus_feats: &[feats::FORCE_FOCUS[1]],
            power_row: Some(159),
            expected_k1: 5 + 12 + 3 + 2 + 2,
            expected_tsl: 10 + 12 + 3 + 2 + 3,
        },
        Row {
            label: "Improved Force Scream (row 160)",
            level: 12,
            wis: 16,
            cha: 14,
            focus_feats: &[],
            power_row: Some(160),
            expected_k1: 5 + 12 + 3 + 2,
            expected_tsl: 10 + 12 + 3 + 2,
        },
        Row {
            label: "Master Force Scream (row 161)",
            level: 15,
            wis: 18, // +4
            cha: 16, // +3
            focus_feats: &[feats::FORCE_FOCUS[0]],
            power_row: Some(161),
            expected_k1: 5 + 15 + 4 + 3 + 1,
            expected_tsl: 10 + 15 + 4 + 3 + 2,
        },
    ];

    for row in &table {
        for (tsl, expected) in [(false, row.expected_k1), (true, row.expected_tsl)] {
            let mut caster = Sheet::dev_jedi();
            caster.level = row.level;
            caster.abilities[Ability::Wisdom as usize] = row.wis;
            caster.abilities[Ability::Charisma as usize] = row.cha;
            caster.feats = row
                .focus_feats
                .iter()
                .fold(Rows::default(), |r, &f| r.with(f));
            caster.flags = if tsl { flags::TSL } else { 0 };

            let got = force::save_dc_for_with_rules(&caster, row.power_row, &rules::DEFAULTS);
            assert_eq!(
                got,
                expected,
                "F3 {} ({})",
                row.label,
                if tsl { "TSL" } else { "K1" }
            );
        }
    }

    // Script VM checks via `run_due`: no caster -> 14; area effect with creator
    // alive -> creator's live DC (including Force Scream row 159); area effect
    // with creator gone -> stored DC.
    let spells = vec![Talent::default(); 162];
    let mut impacts = vec![String::new(); 162];
    impacts[159] = "dc_impact".to_string();
    let lib = force_test_library(spells, impacts);
    let base = approved_tests::proving_ground();
    let module = base.module().expect("module").clone();
    let mut rng = sim::rng::SimRng::new(1, 0);

    for tsl in [false, true] {
        let mut creator_sheet = Sheet::dev_jedi();
        creator_sheet.level = 10;
        creator_sheet.abilities[Ability::Wisdom as usize] = 16; // +3
        creator_sheet.abilities[Ability::Charisma as usize] = 14; // +2
        creator_sheet.feats = Rows::default().with(feats::FORCE_FOCUS[0]);
        creator_sheet.flags = if tsl { flags::TSL } else { 0 };

        let expected_creator_dc = if tsl {
            10 + 10 + 3 + 2 + 2
        } else {
            5 + 10 + 3 + 2 + 1
        };
        let stored_fallback_dc = 19;

        // 1. No caster (caller is not a creature): 14 in both games.
        let no_caster = Cast {
            caster: ObjectId(999),
            row: 159,
            target: ObjectId::INVALID,
            at: [0.0; 3],
            caught: Vec::new(),
            rolled: Vec::new(),
            from_item: false,
            area_effect: None,
            delivery: sim::script::CastDelivery::RealTime,
        };
        assert_eq!(
            run_cast_global(&lib, &module, &[], no_caster, &mut rng, "dc"),
            14,
            "no-caster DC tsl={tsl}"
        );

        // 2. Area effect whose creator is alive -> asks creator's DC for row 159.
        let things_alive = vec![make_thing(10, creator_sheet, Vec::new())];
        let aoe_cast = Cast {
            caster: ObjectId(999),
            row: 159,
            target: ObjectId::INVALID,
            at: [0.0; 3],
            caught: Vec::new(),
            rolled: Vec::new(),
            from_item: false,
            area_effect: Some(AreaEffectCast {
                creator: ObjectId(10),
                stored_dc: stored_fallback_dc,
                last_power: Some(159),
                level: 10,
            }),
            delivery: sim::script::CastDelivery::RealTime,
        };
        assert_eq!(
            run_cast_global(
                &lib,
                &module,
                &things_alive,
                aoe_cast.clone(),
                &mut rng,
                "dc"
            ),
            expected_creator_dc,
            "AoE DC with living creator tsl={tsl}"
        );

        // 3. Area effect whose creator is gone -> returns stored fallback DC.
        assert_eq!(
            run_cast_global(&lib, &module, &[], aoe_cast, &mut rng, "dc"),
            stored_fallback_dc,
            "AoE DC with missing creator tsl={tsl}"
        );
    }
}

// ============================================================================
// F4: Force Point Cost (every alignment tenth, CHA mod, party vs enemy, K1 vs TSL)
// ============================================================================

#[test]
fn f4_force_cost_k1_and_tsl_table() {
    approved_tests::init_stage_plugins();
    let rules_tbl = ForceRules {
        adjust: shipped_force_adjust(),
        sides: vec![Side::Light, Side::Dark, Side::Neutral],
        masks: Vec::new(),
        rooms: Vec::new(),
    };
    let base: u16 = 20;

    for tenth in 0u8..=10 {
        let align = tenth * 10;
        let [good_factor, evil_factor] = rules_tbl.adjust[usize::from(tenth)];

        for (row, factor) in [(0u16, good_factor), (1u16, evil_factor), (2u16, 1.0f32)] {
            for cha_score in [10u8, 18u8] {
                let cha_mod = (i32::from(cha_score) - 10).div_euclid(2);
                for party in [true, false] {
                    let mut k1_sheet = Sheet::dev_jedi();
                    k1_sheet.good_evil = align;
                    k1_sheet.abilities[Ability::Charisma as usize] = cha_score;
                    k1_sheet.flags = 0;
                    let expected_k1 = if party {
                        (f32::from(base) * factor) as i32
                    } else {
                        i32::from(base)
                    };
                    let got_k1 = rules_tbl.cost_with_rules(
                        row,
                        base,
                        &k1_sheet,
                        party,
                        40, // K1 ignores room rating
                        &rules::DEFAULTS,
                    );
                    assert_eq!(
                        got_k1, expected_k1,
                        "F4 K1 align={align} row={row} cha={cha_score} party={party}"
                    );

                    let mut tsl_sheet = k1_sheet;
                    tsl_sheet.flags = flags::TSL;
                    let mut tsl_factor = factor;
                    if tsl_factor > 1.0 && cha_mod > 0 {
                        tsl_factor = (tsl_factor - 0.05 * cha_mod as f32).max(1.0);
                    }
                    let expected_tsl = if party {
                        ((f32::from(base) * tsl_factor) as i32).max(1)
                    } else {
                        i32::from(base).max(1)
                    };
                    let got_tsl = rules_tbl.cost_with_rules(
                        row,
                        base,
                        &tsl_sheet,
                        party,
                        0,
                        &rules::DEFAULTS,
                    );
                    assert_eq!(
                        got_tsl, expected_tsl,
                        "F4 TSL align={align} row={row} cha={cha_score} party={party}"
                    );
                }
            }
        }
    }

    // K1 has no min-1 floor when a cost truncates to 0 (base=1, light align 100 => 0.5 -> 0),
    // while TSL floors at 1.
    let mut light_pc = Sheet::dev_jedi();
    light_pc.good_evil = 100;
    light_pc.flags = 0;
    assert_eq!(
        rules_tbl.cost_with_rules(0, 1, &light_pc, true, 0, &rules::DEFAULTS),
        0,
        "F4 K1 truncates 1 * 0.5 to 0 with no min-1 floor"
    );
    light_pc.flags = flags::TSL;
    assert_eq!(
        rules_tbl.cost_with_rules(0, 1, &light_pc, true, 0, &rules::DEFAULTS),
        1,
        "F4 TSL floors adjusted cost at 1"
    );
}

// ============================================================================
// F5: Maximum Force Points (K1 Soldier+Jedi PC, TSL Consular+Jedi Master, Droid)
// ============================================================================

#[test]
fn f5_maximum_force_points_k1_and_tsl_table() {
    approved_tests::init_stage_plugins();
    // 1. K1 player character: 5 Soldier levels (no Force die) + 3 Jedi Guardian (d4)
    //    WIS 14 (+2), CHA 12 (+1) => 3 * (4 + 2 + 1) = 21.
    let mut k1_pc = Sheet::dev_jedi();
    k1_pc.flags = flags::PLAYER_CHARACTER;
    k1_pc.level = 8;
    k1_pc.max_fp = 12;
    k1_pc.force_levels = [3, 0, 0, 0];
    k1_pc.abilities[Ability::Wisdom as usize] = 14;
    k1_pc.abilities[Ability::Charisma as usize] = 12;
    k1_pc.feats = Rows::default();
    assert_eq!(
        k1_pc.force_points_with_rules(&rules::DEFAULTS),
        21,
        "F5 K1 PC with 5 Soldier + 3 Guardian counts only Force levels"
    );

    // 1b. K1 PC has NO floor at total level when WIS+CHA are low:
    //     5 Soldier + 3 Guardian, WIS 6 (-2), CHA 6 (-2) => 3 * max(1, 4 - 4) = 3 (< level 8).
    let mut k1_pc_low = k1_pc;
    k1_pc_low.abilities[Ability::Wisdom as usize] = 6;
    k1_pc_low.abilities[Ability::Charisma as usize] = 6;
    assert_eq!(
        k1_pc_low.force_points_with_rules(&rules::DEFAULTS),
        3,
        "F5 K1 PC has no floor at total level (1 per Force level)"
    );

    // 1c. Force Sensitive adds +40 on top of the PC Force-level sum.
    let mut k1_pc_sens = k1_pc;
    k1_pc_sens.feats = Rows::default().with(feats::FORCE_SENSITIVE);
    assert_eq!(
        k1_pc_sens.force_points_with_rules(&rules::DEFAULTS),
        61,
        "F5 K1 PC with Force Sensitive adds +40"
    );

    // 2. TSL player character: 15 Consular (d8) + 5 Jedi Master (d10), full Dark Side mastery,
    //    WIS 16 (+3), CHA 18 (+4 ignored in TSL), bonus_fp = 20.
    //    = 15*(8+3) + 5*(10+3) + 20 + 50 (counted ONCE, not 100!) = 300.
    let mut tsl_pc = Sheet::dev_jedi();
    tsl_pc.flags = flags::TSL | flags::PLAYER_CHARACTER;
    tsl_pc.level = 20;
    tsl_pc.max_fp = 170;
    tsl_pc.force_levels = [0, 0, 15, 5];
    tsl_pc.abilities[Ability::Wisdom as usize] = 16;
    tsl_pc.abilities[Ability::Charisma as usize] = 18;
    tsl_pc.good_evil = 0;
    tsl_pc.bonus_fp = 20;
    tsl_pc.mastery = mastery::ELIGIBLE | mastery::CONSULAR | mastery::MYSTIC_PRESTIGE;
    tsl_pc.feats = Rows::default();
    assert_eq!(
        tsl_pc.mastery_fp_with_rules(&rules::DEFAULTS),
        50,
        "F5 TSL Dark Consular + Jedi Master mastery counts +50 once"
    );
    assert_eq!(
        tsl_pc.force_points_with_rules(&rules::DEFAULTS),
        300,
        "F5 TSL Consular/Jedi Master PC max FP"
    );

    // 3. Companion (non-PC) keeps total-level formula with floor at level.
    let mut comp = k1_pc_low;
    comp.flags = 0;
    assert_eq!(
        comp.force_points_with_rules(&rules::DEFAULTS),
        8,
        "F5 non-PC Jedi keeps floor at total level"
    );

    // 4. Droid always has 0 max FP.
    let mut droid = k1_pc;
    droid.flags |= flags::DROID;
    assert_eq!(
        droid.force_points_with_rules(&rules::DEFAULTS),
        0,
        "F5 droid has 0 max FP"
    );

    // 5. Snapshot round-trip preserves `force_levels` and `PLAYER_CHARACTER`.
    let base = approved_tests::proving_ground();
    let mut world = SimWorld::new(WorldConfig::one_seat(), base.clone()).expect("world");
    let mut snap = world.snapshot();
    let avatar = snap
        .entities
        .iter_mut()
        .find(|e| matches!(e.kind, Kind::Avatar(_)))
        .expect("avatar");
    avatar.sheet = Some(tsl_pc);
    world.restore_from(&snap, &base).expect("restore");
    let encoded = world.snapshot().encode();
    let decoded = Snapshot::decode(&encoded).expect("decode snapshot");
    let round_sheet = decoded
        .entities
        .iter()
        .find(|e| matches!(e.kind, Kind::Avatar(_)))
        .and_then(|e| e.sheet)
        .expect("sheet");
    assert_eq!(round_sheet.force_levels, [0, 0, 15, 5]);
    assert_ne!(round_sheet.flags & flags::PLAYER_CHARACTER, 0);
}

// ============================================================================
// F1: Force Point Regeneration (K1 & TSL, Classic vs Real-Time)
// ============================================================================

#[test]
fn f1_force_regeneration_k1_and_tsl_table() {
    approved_tests::init_stage_plugins();
    let book = &rules::DEFAULTS;
    let tsl_tbl = tsl_fp_table();

    let mut k1_sheet = Sheet::dev_jedi();
    k1_sheet.flags = 0;
    k1_sheet.level = 10;
    k1_sheet.max_fp = 100;
    k1_sheet.abilities[Ability::Wisdom as usize] = 10;
    k1_sheet.abilities[Ability::Charisma as usize] = 10;
    assert_eq!(k1_sheet.force_points_with_rules(book), 100);

    // K1 Classic OOC: empty 100 FP pool refills in 100 s (1000 hundredths in 10 s).
    let mut st = ForceState::default();
    let mut fp = 0;
    force::regenerate_k1_with_rules(
        &mut st,
        &mut fp,
        &k1_sheet,
        K1ForceRegeneration::K1_SHIPPED,
        (false, 0),
        10_000,
        book,
    );
    assert_eq!(fp, 1000, "F1 K1 Classic OOC: 10% of 100 FP in 10 s");

    // K1 Classic OOC with +50 bonus FP: 1% of 150 FP = 1.5 FP/s => 1500 hundredths in 10 s.
    let mut st = ForceState::default();
    let mut fp = 0;
    force::regenerate_k1_with_rules(
        &mut st,
        &mut fp,
        &k1_sheet,
        K1ForceRegeneration::K1_SHIPPED,
        (false, 50),
        10_000,
        book,
    );
    assert_eq!(fp, 1500, "F1 K1 Classic OOC with +50 bonus FP");

    // K1 Classic in combat: forceregen=0.0 => floor 0.0001 FP/s => 1 hundredth in 100 s.
    let mut st = ForceState::default();
    let mut fp = 0;
    force::regenerate_k1_with_rules(
        &mut st,
        &mut fp,
        &k1_sheet,
        K1ForceRegeneration::K1_SHIPPED,
        (true, 0),
        100_000,
        book,
    );
    assert_eq!(fp, 1, "F1 K1 Classic in-combat floor 0.0001 FP/s");

    // TSL Classic OOC: 90 s refill vs Real-Time 15 s refill.
    let mut tsl_sheet = Sheet::dev_jedi();
    tsl_sheet.flags = flags::TSL;
    tsl_sheet.level = 10;
    tsl_sheet.max_fp = 90;
    tsl_sheet.abilities[Ability::Wisdom as usize] = 10;
    tsl_sheet.feats = Rows::default();
    tsl_sheet.form = 0;
    tsl_sheet.good_evil = 50;
    assert_eq!(tsl_sheet.force_points_with_rules(book), 90);

    let mut st_c = ForceState::default();
    let mut fp_c = 0;
    force::regenerate_tsl_classic_with_rules(
        &mut st_c,
        &mut fp_c,
        &tsl_sheet,
        tsl_tbl,
        (false, 0, 0, 0),
        10_000,
        book,
    );
    assert_eq!(fp_c, 1000, "F1 TSL Classic OOC refills in 90 s");

    let mut st_rt = ForceState::default();
    let mut fp_rt = 0;
    force::regenerate_tsl_with_rules(
        &mut st_rt,
        &mut fp_rt,
        &tsl_sheet,
        tsl_tbl,
        (false, 0, 0, 0),
        10_000,
        book,
    );
    assert_eq!(fp_rt, 6000, "F1 TSL Real-Time OOC keeps 15 s refill");

    // TSL Classic in combat: base 0.1 => 900 s refill (100 hundredths in 10 s).
    let mut st_ic = ForceState::default();
    let mut fp_ic = 0;
    force::regenerate_tsl_classic_with_rules(
        &mut st_ic,
        &mut fp_ic,
        &tsl_sheet,
        tsl_tbl,
        (true, 0, 0, 0),
        10_000,
        book,
    );
    assert_eq!(fp_ic, 100, "F1 TSL Classic in combat base 0.1");

    // TSL Niman (263 with lightsaber): in-combat base 0.3 * 1.0 = 0.3 => 300 hundredths in 10 s.
    let mut tsl_niman = tsl_sheet;
    tsl_niman.form = 263;
    let mut st_n = ForceState::default();
    let mut fp_n = 0;
    force::regenerate_tsl_classic_with_rules(
        &mut st_n,
        &mut fp_n,
        &tsl_niman,
        tsl_tbl,
        (true, 0, 0, 0),
        10_000,
        book,
    );
    assert_eq!(fp_n, 300, "F1 TSL Niman in-combat base 0.3");

    // TSL Force Affinity (267): in-combat base 0.6 * 1.0 = 0.6 => 600 hundredths in 10 s.
    let mut tsl_aff = tsl_sheet;
    tsl_aff.form = 267;
    let mut st_a = ForceState::default();
    let mut fp_a = 0;
    force::regenerate_tsl_classic_with_rules(
        &mut st_a,
        &mut fp_a,
        &tsl_aff,
        tsl_tbl,
        (true, 0, 0, 0),
        10_000,
        book,
    );
    assert_eq!(fp_a, 600, "F1 TSL Force Affinity in-combat base 0.6");

    // TSL Force Focus (265): +0.5 rate => in combat 0.1 + 0.5 = 0.6 => 600 hundredths in 10 s.
    let mut tsl_foc = tsl_sheet;
    tsl_foc.form = 265;
    let mut st_f = ForceState::default();
    let mut fp_f = 0;
    force::regenerate_tsl_classic_with_rules(
        &mut st_f,
        &mut fp_f,
        &tsl_foc,
        tsl_tbl,
        (true, 0, 0, 0),
        10_000,
        book,
    );
    assert_eq!(fp_f, 600, "F1 TSL Force Focus adds +0.5 rate");

    // TSL room Force rating (+50): light side (>=60) gains +50%, dark side (<=40) loses 50%.
    let mut tsl_light = tsl_sheet;
    tsl_light.good_evil = 60;
    let mut st_l = ForceState::default();
    let mut fp_l = 0;
    force::regenerate_tsl_classic_with_rules(
        &mut st_l,
        &mut fp_l,
        &tsl_light,
        tsl_tbl,
        (false, 0, 50, 0),
        10_000,
        book,
    );
    assert_eq!(
        fp_l, 1500,
        "F1 TSL light side gains +50% in Force rating 50 room"
    );

    let mut tsl_dark = tsl_sheet;
    tsl_dark.good_evil = 40;
    let mut st_d = ForceState::default();
    let mut fp_d = 0;
    force::regenerate_tsl_classic_with_rules(
        &mut st_d,
        &mut fp_d,
        &tsl_dark,
        tsl_tbl,
        (false, 0, 50, 0),
        10_000,
        book,
    );
    assert_eq!(
        fp_d, 500,
        "F1 TSL dark side loses 50% in Force rating 50 room"
    );

    // World-level checks: stealth = OOC, party-only in K1 Classic, enemy regens in K1 RT.
    struct RulesKotorMod(Vec<SimModeSpec>);
    impl ModHooks for RulesKotorMod {
        fn hooks(&self) -> Hooks {
            Hooks {
                sim_modes: self.0.clone(),
                ..Hooks::default()
            }
        }
        fn digest(&self) -> [u8; 32] {
            [0x67; 32]
        }
        fn sim_modes(&self) -> &[SimModeSpec] {
            &self.0
        }
    }

    let run_world_regen = |classic: bool, stealth: bool, in_combat: bool| -> (i32, i32) {
        let mut party_sheet = k1_sheet;
        party_sheet.flags = 0;
        if stealth {
            party_sheet.feats = party_sheet.feats.with(feats::FORCE_CAMOUFLAGE);
        }
        let mut enemy_sheet = party_sheet;
        enemy_sheet.faction = sim::combat::sheet::factions::HOSTILE_1;

        let base = approved_tests::proving_ground();
        let mut module = (**base.module().expect("module")).clone();
        if in_combat {
            module.repute = sim::module::Repute::at_war([
                sim::combat::sheet::factions::PLAYER,
                sim::combat::sheet::factions::HOSTILE_1,
            ]);
        }
        let [ex, ey, ez] = module.entry.position;
        module.placements.push(sim::module::Placement::Own(
            sim::module::ObjectData::creature(
                "f1_enemy",
                "f1_enemy",
                [ex + 2.0, ey, ez],
                enemy_sheet,
            ),
        ));
        let mut base_level = base.with_module(module);
        if classic {
            base_level = base_level.with_mods(Some(Arc::new(RulesKotorMod(vec![SimModeSpec {
                mod_index: 0,
                caps: ModeCaps::RULES_KOTOR | ModeCaps::FORCE_CAST,
                ground_nav: false,
                switchable: true,
            }]))));
        }
        let mut world = SimWorld::new(WorldConfig::one_seat(), base_level.clone()).expect("world");
        let mut snap = world.snapshot();
        snap.in_combat = in_combat;
        if classic {
            snap.active_sim_modes = vec![0];
        }
        let avatar_id;
        {
            let avatar = snap
                .entities
                .iter_mut()
                .find(|e| matches!(e.kind, Kind::Avatar(_)))
                .expect("avatar");
            avatar_id = avatar.id;
            avatar.sheet = Some(party_sheet);
            let mut af = sim::combat::Fighter::of(&party_sheet);
            af.fp = 0;
            af.covert.stealth = stealth;
            if in_combat && !stealth {
                af.combat_until = 60_000;
            }
            avatar.fighter = Some(af);
        }
        let enemy_id;
        {
            let enemy = snap
                .entities
                .iter_mut()
                .find(|e| matches!(e.kind, Kind::Object(sim::module::ObjectKind::Creature, _)))
                .expect("spawned enemy creature");
            enemy_id = enemy.id;
            enemy.sheet = Some(enemy_sheet);
            let mut ef = sim::combat::Fighter::of(&enemy_sheet);
            ef.fp = 0;
            if in_combat {
                ef.target = Some(avatar_id);
                ef.combat_until = u64::MAX;
                ef.force.stunned_until = u64::MAX;
            }
            enemy.fighter = Some(ef);
        }

        world.restore_from(&snap, &base_level).expect("restore");
        let empty = TickInput::default();
        let mut elapsed_ms = 0u64;
        let mut t = 0u64;
        while elapsed_ms < 10_000 {
            t += 1;
            let dt = TickRate::default().msec(t);
            elapsed_ms += u64::from(dt);
            step(&mut world, t, &empty, dt, StepReason::Authority);
        }
        let after = world.snapshot();
        let party_fp = after
            .entities
            .iter()
            .find(|e| e.id == avatar_id)
            .and_then(|e| e.fighter)
            .map_or(-1, |f| f.fp);
        let enemy_fp = after
            .entities
            .iter()
            .find(|e| e.id == enemy_id)
            .and_then(|e| e.fighter)
            .map_or(-1, |f| f.fp);
        (party_fp, enemy_fp)
    };

    let (party_c_ooc, enemy_c_ooc) = run_world_regen(true, false, false);
    assert!(
        (990..=1010).contains(&party_c_ooc),
        "F1 K1 Classic OOC party regains ~10% in 10 s (got {party_c_ooc})"
    );
    assert_eq!(
        enemy_c_ooc, 0,
        "F1 K1 Classic OOC enemy does not regenerate"
    );

    let (party_c_stealth, enemy_c_stealth) = run_world_regen(true, true, true);
    assert!(
        (990..=1010).contains(&party_c_stealth),
        "F1 K1 Classic stealth counts as out of combat (got {party_c_stealth})"
    );
    assert_eq!(enemy_c_stealth, 0, "F1 K1 Classic combat enemy stays 0");

    let (party_c_ic, enemy_c_ic) = run_world_regen(true, false, true);
    assert!(
        party_c_ic <= 1,
        "F1 K1 Classic in combat barely regenerates (got {party_c_ic})"
    );
    assert_eq!(enemy_c_ic, 0, "F1 K1 Classic in combat enemy stays 0");

    let (party_rt_ooc, enemy_rt_ooc) = run_world_regen(false, false, false);
    assert!(
        party_rt_ooc >= 6000 && enemy_rt_ooc >= 6000,
        "F1 K1 Real-Time keeps fast regen for both party ({party_rt_ooc}) and enemy ({enemy_rt_ooc})"
    );
}

// ============================================================================
// F6: Force Resistance (non-stacking cap 128, non-hostile, item power, AoE)
// ============================================================================

#[test]
fn f6_force_resistance_k1_and_tsl_table() {
    approved_tests::init_stage_plugins();
    let mut spells = vec![Talent::default(); 12];
    spells[10] = Talent {
        hostile: true,
        innate: 3, // item caster level = 2*3 - 1 = 5
        ..Talent::default()
    };
    spells[11] = Talent {
        hostile: false,
        innate: 1,
        ..Talent::default()
    };
    let mut impacts = vec![String::new(); 12];
    impacts[10] = "resist_impact".to_string();
    impacts[11] = "resist_impact".to_string();
    let lib = force_test_library(spells, impacts);
    let base = approved_tests::proving_ground();
    let module = base.module().expect("module").clone();

    assert_eq!(
        force::resistance_with_rules(20, 2, 200, &rules::DEFAULTS),
        128,
        "F6 Force resistance caps at 128"
    );

    let mk_res = |amount: i16, spell: u16| Lasting {
        modifies: Modifies::ForceResistance,
        amount,
        of: 0,
        until: 10_000,
        spell,
        by: 0,
        id: u32::from(spell),
        at: 0,
        third: 0,
        subtype: Default::default(),
    };

    for tsl in [false, true] {
        let mut caster = Sheet::dev_jedi();
        caster.level = 15;
        caster.flags = if tsl { flags::TSL } else { 0 };

        let mut target = Sheet::dev_jedi();
        target.level = 5;
        target.flags = if tsl { flags::TSL } else { 0 };

        // 1. Two ForceResistance effects: 15 and 20 -> max 20 (NOT sum 35).
        let lasting_two = vec![mk_res(15, 1), mk_res(20, 2)];
        let things_two = vec![
            make_thing(1, caster, Vec::new()),
            make_thing(2, target, lasting_two),
        ];
        let hostile_cast = Cast {
            caster: ObjectId(1),
            row: 10,
            target: ObjectId(2),
            at: [0.0; 3],
            caught: vec![ObjectId(2)],
            rolled: Vec::new(),
            from_item: false,
            area_effect: None,
            delivery: sim::script::CastDelivery::RealTime,
        };
        let mut resisted_count = 0;
        let mut rng = sim::rng::SimRng::new(42, 0);
        for _ in 0..200 {
            if run_cast_global(
                &lib,
                &module,
                &things_two,
                hostile_cast.clone(),
                &mut rng,
                "res",
            ) == 1
            {
                resisted_count += 1;
            }
        }
        assert!(
            resisted_count < 80,
            "F6 two Force resistance effects (15 & 20) keep max 20, not sum 35 (resisted {resisted_count}/200, tsl={tsl})"
        );

        // 2. Non-hostile power (row 11) cannot be resisted even against resistance 128.
        let things_high = vec![
            make_thing(1, caster, Vec::new()),
            make_thing(2, target, vec![mk_res(128, 1)]),
        ];
        let non_hostile_cast = Cast {
            row: 11,
            ..hostile_cast.clone()
        };
        assert_eq!(
            run_cast_global(
                &lib,
                &module,
                &things_high,
                non_hostile_cast,
                &mut rng,
                "res"
            ),
            0,
            "F6 non-hostile power cannot be resisted (tsl={tsl})"
        );

        // 3. Item power (row 10, innate 3 => caster level 2*3 - 1 = 5, ignoring user's level 15):
        //    Against resistance 26, max roll is 20 + 5 = 25 < 26 => ALWAYS resisted!
        let things_item = vec![
            make_thing(1, caster, Vec::new()),
            make_thing(2, target, vec![mk_res(26, 1)]),
        ];
        let item_cast = Cast {
            from_item: true,
            ..hostile_cast.clone()
        };
        for _ in 0..50 {
            assert_eq!(
                run_cast_global(
                    &lib,
                    &module,
                    &things_item,
                    item_cast.clone(),
                    &mut rng,
                    "res"
                ),
                1,
                "F6 item power uses 2*innate - 1 = 5 so 20+5 < 26 always resists (tsl={tsl})"
            );
        }
    }
}

// ============================================================================
// F8: Classic Split Cast (spends FP at cast point; 0 spent on death or switch)
// ============================================================================

struct OneShotCastHook {
    pending: Mutex<Option<SimCmdStartCastPower>>,
}

struct OneShotCastAdapter(Arc<OneShotCastHook>);

impl CombatTickHook for OneShotCastAdapter {
    fn combat_tick(&self, _ctx: &CombatStepCtx, host: &mut dyn SimV7Host) {
        if let Some(cmd) = self.0.pending.lock().unwrap().take() {
            let _ = host.emit_sim_cmd(0, ValidatedSimCmd::StartCastPower(cmd));
        }
    }
}

struct OneShotCastMod {
    hook: Arc<OneShotCastHook>,
    specs: Vec<SimModeSpec>,
}

impl ModHooks for OneShotCastMod {
    fn hooks(&self) -> Hooks {
        let mut hooks = Hooks {
            sim_modes: self.specs.clone(),
            ..Hooks::default()
        };
        hooks
            .combat_tick
            .insert(
                HookKey {
                    mod_index: 0,
                    priority: 0,
                    entry: 0,
                },
                Box::new(OneShotCastAdapter(Arc::clone(&self.hook))),
            )
            .unwrap();
        hooks
    }
    fn digest(&self) -> [u8; 32] {
        [0x68; 32]
    }
    fn sim_modes(&self) -> &[SimModeSpec] {
        &self.specs
    }
}

fn setup_split_cast_world(
    conjure_ms: u16,
    spell_row: u16,
    cost: u16,
) -> (SimWorld, Level, SimId, Arc<OneShotCastHook>) {
    let mut spells = vec![Talent::default(); usize::from(spell_row) + 1];
    spells[usize::from(spell_row)] = Talent {
        hostile: false,
        conjure_ms,
        cast_ms: 1000,
        ..Talent::default()
    };
    let mut impacts = vec![String::new(); usize::from(spell_row) + 1];
    impacts[usize::from(spell_row)] = "noop_impact".to_string();
    setup_cast_world(force_test_library(spells, impacts), spell_row, cost)
}

/// A world in a Classic mode with the scripts of `lib`, whose player casts
/// `spell_row` for `cost` Force points at the first step.
fn setup_cast_world(
    lib: Library,
    spell_row: u16,
    cost: u16,
) -> (SimWorld, Level, SimId, Arc<OneShotCastHook>) {
    let base = approved_tests::proving_ground();
    let mut module = (**base.module().expect("module")).clone();
    if module.force_costs.len() <= usize::from(spell_row) {
        module.force_costs.resize(usize::from(spell_row) + 1, 0);
    }
    module.force_costs[usize::from(spell_row)] = cost;
    module.force = ForceRules::default();

    let hook = Arc::new(OneShotCastHook {
        pending: Mutex::new(None),
    });
    let level = base
        .with_module(module)
        .with_scripts(lib)
        .with_mods(Some(Arc::new(OneShotCastMod {
            hook: Arc::clone(&hook),
            specs: vec![SimModeSpec {
                mod_index: 0,
                caps: ModeCaps::COMBAT_ACTION | ModeCaps::FORCE_CAST | ModeCaps::RULES_KOTOR,
                ground_nav: false,
                switchable: true,
            }],
        })));
    let mut world = SimWorld::new(WorldConfig::one_seat(), level.clone()).expect("world");

    let mut snap = world.snapshot();
    snap.active_sim_modes = vec![0];
    let avatar = snap
        .entities
        .iter_mut()
        .find(|e| matches!(e.kind, Kind::Avatar(_)))
        .expect("avatar");
    let caster_id = avatar.id;
    let mut sheet = Sheet::dev_jedi();
    sheet.max_fp = 100;
    sheet.abilities[Ability::Wisdom as usize] = 10;
    sheet.abilities[Ability::Charisma as usize] = 10;
    sheet.powers.insert(spell_row);
    avatar.sheet = Some(sheet);
    let mut f = sim::combat::Fighter::of(&sheet);
    f.fp = 10_000;
    avatar.fighter = Some(f);
    world.restore_from(&snap, &level).expect("restore");

    *hook.pending.lock().unwrap() = Some(SimCmdStartCastPower {
        kind: sim_cmd::START_CAST_POWER,
        flags: cast_flags::AT_POINT,
        caster: caster_id.0,
        target: caster_id.0,
        target_pos: [0.0; 3],
        spell_row,
        pad: 0,
    });

    (world, level, caster_id, hook)
}

#[test]
fn f8_classic_split_cast_spends_at_cast_point_and_drops_on_death_or_switch() {
    approved_tests::init_stage_plugins();
    const SPELL_ROW: u16 = 35;
    const COST: u16 = 20;
    const CONJURE_MS: u16 = 500;
    let empty = TickInput::default();

    // Case 1: Normal completion — FP is NOT spent at start, IS spent once `conjure_ms` elapses.
    {
        let (mut world, _level, caster_id, _hook) =
            setup_split_cast_world(CONJURE_MS, SPELL_ROW, COST);
        let fp_of = |w: &mut SimWorld| {
            w.snapshot()
                .entities
                .iter()
                .find(|e| e.id == caster_id)
                .and_then(|e| e.fighter)
                .unwrap()
                .fp
        };
        step_tick(&mut world, 1, &empty);
        assert_eq!(
            fp_of(&mut world),
            10_000,
            "F8 FP must not be spent at start of conjure"
        );
        assert!(
            world
                .snapshot()
                .entities
                .iter()
                .find(|e| e.id == caster_id)
                .and_then(|e| e.fighter)
                .unwrap()
                .force
                .pending_cast
                .is_some(),
            "F8 pending_cast must be stored during conjure"
        );

        let encoded = world.snapshot().encode();
        let decoded = Snapshot::decode(&encoded).expect("decode snapshot with pending_cast");
        assert!(
            decoded
                .entities
                .iter()
                .find(|e| e.id == caster_id)
                .and_then(|e| e.fighter)
                .unwrap()
                .force
                .pending_cast
                .is_some(),
            "F8 snapshot round-trip preserves pending_cast"
        );

        let mut t = 1u64;
        let mut elapsed_ms = 0u64;
        while elapsed_ms <= u64::from(CONJURE_MS) + 50 {
            t += 1;
            let dt = TickRate::default().msec(t);
            elapsed_ms += u64::from(dt);
            step(&mut world, t, &empty, dt, StepReason::Authority);
        }
        let after_fp = fp_of(&mut world);
        assert!(
            after_fp <= 10_000 - i32::from(COST) * 100 + 200,
            "F8 FP must be spent at cast point (got {after_fp})"
        );
        assert!(
            world
                .snapshot()
                .entities
                .iter()
                .find(|e| e.id == caster_id)
                .and_then(|e| e.fighter)
                .unwrap()
                .force
                .pending_cast
                .is_none(),
            "F8 pending_cast clears at cast point"
        );
    }

    // Case 2: Caster dies before cast point -> 0 FP spent!
    {
        let (mut world, level, caster_id, _hook) =
            setup_split_cast_world(CONJURE_MS, SPELL_ROW, COST);
        step_tick(&mut world, 1, &empty);
        let mut snap = world.snapshot();
        let caster = snap
            .entities
            .iter_mut()
            .find(|e| e.id == caster_id)
            .unwrap();
        let f = caster.fighter.as_mut().unwrap();
        f.hp = 0;
        f.life = Life::Dead;
        world
            .restore_from(&snap, &level)
            .expect("restore dead caster");

        let mut t = 1u64;
        let mut elapsed_ms = 0u64;
        while elapsed_ms <= u64::from(CONJURE_MS) + 200 {
            t += 1;
            let dt = TickRate::default().msec(t);
            elapsed_ms += u64::from(dt);
            step(&mut world, t, &empty, dt, StepReason::Authority);
        }
        let after_f = world
            .snapshot()
            .entities
            .iter()
            .find(|e| e.id == caster_id)
            .and_then(|e| e.fighter)
            .unwrap();
        assert_eq!(after_f.fp, 10_000, "F8 dead caster spends 0 FP");
        assert!(after_f.force.pending_cast.is_none());
    }

    // Case 3: Mode switches before cast point -> step 12 drops pending_cast, 0 FP spent!
    {
        let (mut world, _level, caster_id, _hook) =
            setup_split_cast_world(CONJURE_MS, SPELL_ROW, COST);
        step_tick(&mut world, 1, &empty);
        let mut switch_input = TickInput::default();
        switch_input.act(
            Seat(0),
            Action::SetModMode {
                mod_index: 0,
                active: false,
            },
        );
        step_tick(&mut world, 2, &switch_input);
        let after_switch = world
            .snapshot()
            .entities
            .iter()
            .find(|e| e.id == caster_id)
            .and_then(|e| e.fighter)
            .unwrap();
        assert!(
            after_switch.force.pending_cast.is_none(),
            "F8 mode switch step 12 must drop pending_cast"
        );
        assert_eq!(after_switch.fp, 10_000, "F8 mode switch spends 0 FP");

        let mut t = 2u64;
        let mut elapsed_ms = 0u64;
        while elapsed_ms <= u64::from(CONJURE_MS) + 200 {
            t += 1;
            let dt = TickRate::default().msec(t);
            elapsed_ms += u64::from(dt);
            step(&mut world, t, &empty, dt, StepReason::Authority);
        }
        let after_wait = world
            .snapshot()
            .entities
            .iter()
            .find(|e| e.id == caster_id)
            .and_then(|e| e.fighter)
            .unwrap();
        assert_eq!(
            after_wait.fp, 10_000,
            "F8 dropped cast never spends FP later"
        );
    }
}

// ============================================================================
// F9: A mod's row with a shape in Classic combat
// ============================================================================

/// In Classic combat a power does what its impact script says. A mod's row
/// with a shape and no script runs the script of the game's own power of the
/// same shape and level, which sees the row of that power. A mod's row with a
/// script of its own runs that script alone. When the game has no power of
/// the level, the next lower level takes its place, else the next higher one.
#[test]
fn f9_classic_casts_a_shape_as_the_games_own_power() {
    use sim::combat::force::{Power, Shapes};
    use sim::combat::spells::{FORCE_POWER_FORCE_SIGHT, FORCE_POWER_LIGHTNING};
    const MOD_ROW: u16 = rules::rows::spells::K2_ROWS;
    approved_tests::init_stage_plugins();
    // The shape and the script of the mod's row, and the row that a script
    // saw.
    let cases = [
        ((Power::Lightning, 2), "", Some(FORCE_POWER_LIGHTNING)),
        ((Power::Lightning, 1), "", Some(FORCE_POWER_LIGHTNING)),
        ((Power::Lightning, 2), "row_impact", Some(MOD_ROW)),
        ((Power::Sight, 3), "", Some(FORCE_POWER_FORCE_SIGHT)),
        ((Power::Grip, 1), "", None),
    ];
    for ((power, level), script, want) in cases {
        let mut impacts = vec![String::new(); usize::from(MOD_ROW) + 1];
        for row in [FORCE_POWER_LIGHTNING, FORCE_POWER_FORCE_SIGHT] {
            impacts[usize::from(row)] = "row_impact".to_string();
        }
        impacts[usize::from(MOD_ROW)] = script.to_string();
        let spells = vec![Talent::default(); impacts.len()];
        let library = force_test_library(spells, impacts)
            .with_shapes(Shapes::from_rows([(MOD_ROW, power, level)]));
        let (mut world, ..) = setup_cast_world(library, MOD_ROW, 20);
        for tick in 1..=3 {
            step_tick(&mut world, tick, &TickInput::default());
        }
        let seen = world.script_state().numbers.get("row").copied();
        // A script's global number has one byte with a sign.
        let want = want.map(|row| i32::from(row as i8));
        assert_eq!(seen, want, "{power:?} {level} {script:?}");
    }
}
