//! Integration and micro-benchmark tests for Seam A: extensible data-driven
//! lightsaber styles (`Style::Desann` / `Style::Tavion`, `BOTH_A4_*` /
//! `BOTH_A5_*` animations, feat-gated `StyleUnlocks`, `core.saber.*` bus keys,
//! and the `desann-tavion-styles` sample mod).

use std::path::{Path, PathBuf};
use std::time::Instant;

use record::{ModManifest, ModSimImpact, classify_mod_sim_impact, parse_style_toml};
use sim::combat::saber::styles::{ModStyle, ModStyles, Who};
use sim::combat::saber::{Kit, Style};
use sim::combat::sheet::{Sheet, Weapon};
use sim::hooks::{HookKey, MoveMod};
use sim::motion::Anim;
use ui::bus::{BusValue, UiDataBus};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates/")
        .parent()
        .expect("repo root")
        .to_path_buf()
}

fn mod_dir(id: &str) -> PathBuf {
    repo_root().join("samples").join("mods").join(id)
}

fn single_saber_weapon() -> Weapon {
    // baseitems row 8 = Lightsaber (single)
    Weapon::plain(8, 2, 8, (2, 2), 1 << 9, [0; 3])
}

#[test]
fn desann_and_tavion_styles_unlock_cycle_animate_and_publish_hud() {
    approved_tests::init_stage_plugins();
    let dir = mod_dir("desann-tavion-styles");
    let manifest = ModManifest::from_file(&dir.join("mod.toml")).expect("parse manifest");
    assert_eq!(manifest.id, "desann-tavion-styles");
    assert_eq!(
        classify_mod_sim_impact(&manifest, &dir, None),
        ModSimImpact::SimAffecting
    );

    // Parse styles/desann-tavion.toml and confirm feat-gated unlocks + HUD metadata.
    let style_text =
        std::fs::read_to_string(dir.join("styles/desann-tavion.toml")).expect("read style toml");
    let parsed = parse_style_toml(
        &style_text,
        "styles/desann-tavion.toml",
        "desann-tavion-styles",
    )
    .expect("parse styles toml");
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0].id, "desann_purple");
    assert_eq!(
        parsed[0].unlock_feats,
        vec![
            "FEAT_DESANN_STYLE_1",
            "FEAT_DESANN_STYLE_2",
            "FEAT_DESANN_STYLE_3"
        ]
    );
    assert_eq!(parsed[0].display_name.as_deref(), Some("Desann (Purple)"));
    assert!(parsed[0].hud_color.is_some());
    assert_eq!(parsed[1].id, "tavion_cyan");
    assert_eq!(
        parsed[1].unlock_feats,
        vec![
            "FEAT_TAVION_STYLE_1",
            "FEAT_TAVION_STYLE_2",
            "FEAT_TAVION_STYLE_3"
        ]
    );
    assert_eq!(parsed[1].display_name.as_deref(), Some("Tavion (Cyan)"));

    // Resolve feat unlocks on a character sheet.
    const DESANN_FEAT: u16 = 240;
    const TAVION_FEAT: u16 = 241;
    let mod_styles_table = ModStyles::of([
        ModStyle {
            id: "desann".into(),
            base: Style::Desann,
            skeleton: String::new(),
            moves: MoveMod::default(),
            who: Who::default(),
            key: HookKey {
                priority: 0,
                mod_index: 0,
                entry: 0,
            },
            unlock_feat_rows: vec![DESANN_FEAT],
            display_name: Some("Strong (Desann)".into()),
            hud_color: Some([168, 61, 245]),
        },
        ModStyle {
            id: "tavion".into(),
            base: Style::Tavion,
            skeleton: String::new(),
            moves: MoveMod::default(),
            who: Who::default(),
            key: HookKey {
                priority: 0,
                mod_index: 0,
                entry: 1,
            },
            unlock_feat_rows: vec![TAVION_FEAT],
            display_name: Some("Fast (Tavion)".into()),
            hud_color: Some([41, 219, 240]),
        },
    ]);
    let unlocks = mod_styles_table.unlocks();

    let mut sheet = Sheet::commoner();
    sheet.weapons[0] = Some(single_saber_weapon());
    for row in [
        sim::combat::sheet::feats::FLURRY[0],
        sim::combat::sheet::feats::CRITICAL_STRIKE[0],
        sim::combat::sheet::feats::POWER_ATTACK[0],
    ] {
        sheet.feats.insert(row);
    }

    let book = rules::RuleBook::defaults();

    // Without Desann/Tavion feats, only vanilla single styles are available.
    let vanilla_kit = Kit::of_with_styles(&sheet, &book, &unlocks);
    let blade = vanilla_kit.blade(0).expect("single saber blade");
    let vanilla_styles = vanilla_kit.singles(blade);
    assert!(!vanilla_styles.contains(&Style::Desann));
    assert!(!vanilla_styles.contains(&Style::Tavion));
    assert_eq!(vanilla_kit.next_single(0, Style::Strong), Some(Style::Fast));

    // Grant both feats: cycling reaches Desann and Tavion and wraps back cleanly.
    sheet.feats.insert(DESANN_FEAT);
    sheet.feats.insert(TAVION_FEAT);
    let mod_kit = Kit::of_with_styles(&sheet, &book, &unlocks);
    let mod_styles = mod_kit.singles(blade);
    assert!(mod_styles.contains(&Style::Desann));
    assert!(mod_styles.contains(&Style::Tavion));
    assert_eq!(mod_kit.next_single(0, Style::Strong), Some(Style::Desann));
    assert_eq!(mod_kit.next_single(0, Style::Desann), Some(Style::Tavion));
    assert_eq!(mod_kit.next_single(0, Style::Tavion), Some(Style::Fast));

    // Verify animation table slots for BOTH_A4_* (Desann) and BOTH_A5_* (Tavion).
    assert_eq!(Style::Desann.anim_base(), Anim::BOTH_A4_T__B_);
    assert_eq!(Style::Tavion.anim_base(), Anim::BOTH_A5_T__B_);
    assert_eq!(
        Style::Desann.anim_offset(),
        Anim::BOTH_A4_T__B_ as i32 - Anim::BOTH_A1_T__B_ as i32
    );
    assert_eq!(
        Style::Tavion.anim_offset(),
        Anim::BOTH_A5_T__B_ as i32 - Anim::BOTH_A1_T__B_ as i32
    );
    assert!(sim::motion::is_saber_swing_anim(Anim::BOTH_A4_T__B_));
    assert!(sim::motion::is_saber_swing_anim(Anim::BOTH_A5_T__B_));

    // Verify Desann is heavy for weary parries + hilt wear, while Tavion is heavy for wear only.
    assert!(combat_action::sabers::duel_rules::heavy(Style::Strong));
    assert!(combat_action::sabers::duel_rules::heavy(Style::Desann));
    assert!(!combat_action::sabers::duel_rules::heavy(Style::Tavion));
    assert!(combat_action::sabers::duel_rules::heavy_wear(Style::Desann));
    assert!(combat_action::sabers::duel_rules::heavy_wear(Style::Tavion));

    // Verify UiDataBus `core.saber.*` population.
    let mut bus = UiDataBus::default();
    bus.populate_saber(
        Some((Style::Desann as u8, "Strong (Desann)", [0.66, 0.24, 0.96])),
        true,
    );
    assert_eq!(bus.get("core.saber.style"), Some(&BusValue::Int(4)));
    assert_eq!(
        bus.get("core.saber.style_name"),
        Some(&BusValue::Text("Strong (Desann)".into()))
    );
    assert_eq!(bus.get("core.saber.lit"), Some(&BusValue::Bool(true)));

    // Standalone zero-WASM overhead sanity check: Kit resolution + style lookup
    // stays well below 50 µs/iter even in unoptimized debug builds.
    let iters = 1_000usize;
    let start = Instant::now();
    let mut acc = 0u32;
    for _ in 0..iters {
        let k = Kit::of_with_styles(&sheet, &book, &unlocks);
        acc = acc.wrapping_add(k.desann as u32 + k.tavion as u32);
    }
    let elapsed_us = start.elapsed().as_secs_f64() * 1e6 / iters as f64;
    assert_eq!(acc, (iters as u32) * 2);
    assert!(
        elapsed_us < 50.0,
        "desann-tavion standalone Kit::of_with_styles took {elapsed_us:.2} µs/iter"
    );
}

#[test]
fn style_unlocks_prevent_feat_leakage_cross_mod_stacking_and_double_apply() {
    approved_tests::init_stage_plugins();
    use sim::SimId;
    use sim::combat::saber::moves::Move;
    use sim::combat::saber::styles::{ModStyle, ModStyles, Who};
    use sim::hooks::{HookKey, HookList, MoveMod, MoveSite, SaberMove};
    use sim::skeleton::stance::{SEQUENCES, StanceSet, StanceSets};

    const FEAT_MEDIUM_MOD: u16 = 310;
    const FEAT_DESANN_A: u16 = 311;
    const FEAT_DESANN_B: u16 = 312;
    const FEAT_BOUND_UNLOCK: u16 = 313;

    let sets = StanceSets::new(
        vec![StanceSet {
            name: "base_skel".into(),
            sequences: [None; SEQUENCES],
            digest: [1; 32],
        }],
        Vec::new(),
        0,
    );

    let mod_styles = ModStyles::of([
        // Mod 0: feat-gated override on vanilla `Medium`
        ModStyle {
            id: "medium_master".into(),
            base: Style::Medium,
            skeleton: String::new(),
            moves: MoveMod {
                damage_permille: 1500,
                swing_time_permille: 1000,
                block_cost_permille: 1000,
            },
            who: Who::default(),
            key: HookKey {
                priority: 0,
                mod_index: 0,
                entry: 0,
            },
            unlock_feat_rows: vec![FEAT_MEDIUM_MOD],
            display_name: None,
            hud_color: None,
        },
        // Mod 1: Desann unlock A
        ModStyle {
            id: "desann_a".into(),
            base: Style::Desann,
            skeleton: String::new(),
            moves: MoveMod {
                damage_permille: 1200,
                swing_time_permille: 1000,
                block_cost_permille: 1000,
            },
            who: Who::default(),
            key: HookKey {
                priority: 0,
                mod_index: 1,
                entry: 0,
            },
            unlock_feat_rows: vec![FEAT_DESANN_A],
            display_name: Some("Desann A".into()),
            hud_color: None,
        },
        // Mod 2: Desann unlock B (must NOT stack onto actors who only own A)
        ModStyle {
            id: "desann_b".into(),
            base: Style::Desann,
            skeleton: String::new(),
            moves: MoveMod {
                damage_permille: 1500,
                swing_time_permille: 1000,
                block_cost_permille: 1000,
            },
            who: Who::default(),
            key: HookKey {
                priority: 0,
                mod_index: 2,
                entry: 0,
            },
            unlock_feat_rows: vec![FEAT_DESANN_B],
            display_name: Some("Desann B".into()),
            hud_color: None,
        },
        // Mod 3: Style with BOTH skeleton and unlock_feats (must apply ONCE, not twice)
        ModStyle {
            id: "bound_plus_unlock".into(),
            base: Style::Strong,
            skeleton: "base_skel".into(),
            moves: MoveMod {
                damage_permille: 1400,
                swing_time_permille: 1000,
                block_cost_permille: 1000,
            },
            who: Who {
                player: true,
                ..Who::default()
            },
            key: HookKey {
                priority: 0,
                mod_index: 3,
                entry: 0,
            },
            unlock_feat_rows: vec![FEAT_BOUND_UNLOCK],
            display_name: None,
            hud_color: None,
        },
    ]);

    let unlocks = mod_styles.unlocks();
    let (_bound_sets, bound) = mod_styles.bind(&sets);
    let hooks: HookList<dyn SaberMove> = HookList::new();
    let site = MoveSite {
        hooks: &hooks,
        styles: &bound,
        unlocks: &unlocks,
        input_ranges: &[],
        components: None,
    };
    let book = rules::RuleBook::defaults();

    // 1. Vanilla fighter without FEAT_MEDIUM_MOD must NOT get Mod 0's 1.5x Medium buff.
    let vanilla_sheet = Sheet::dev_jedi();
    let vanilla_kit = Kit::of_with_styles(&vanilla_sheet, &book, &unlocks);
    assert_eq!(
        site.eval_for_kit(
            SimId(1),
            Some(Style::Medium),
            0,
            Move::A_TL2BR,
            0,
            &vanilla_kit
        ),
        None
    );

    // 2. Fighter with FEAT_DESANN_A only gets 1.2x (not 1.2x * 1.5x from Mod 2)
    //    and gets Mod 1's HUD metadata (not Mod 2's).
    let mut sheet_a = Sheet::dev_jedi();
    sheet_a.feats.insert(FEAT_DESANN_A);
    let kit_a = Kit::of_with_styles(&sheet_a, &book, &unlocks);
    let eval_a = site
        .eval_for_kit(SimId(1), Some(Style::Desann), 0, Move::A_TL2BR, 0, &kit_a)
        .expect("Desann A applies");
    assert_eq!(eval_a.damage_permille, 1200);
    assert_eq!(
        unlocks
            .hud_meta_for(Style::Desann, kit_a.unlock_mask)
            .and_then(|(name, _)| name),
        Some("Desann A")
    );

    // 3. Style with both `skeleton` and `unlock_feats` applies ONCE (1400, not 1960)
    //    when feat is owned, and ZERO times when feat is absent.
    let bound_set_num = bound[0].set;
    assert_eq!(
        site.eval_for_kit(
            SimId(1),
            Some(Style::Strong),
            bound_set_num,
            Move::A_TL2BR,
            0,
            &vanilla_kit
        ),
        None
    );
    let mut sheet_bound = Sheet::dev_jedi();
    sheet_bound.feats.insert(FEAT_BOUND_UNLOCK);
    let kit_bound = Kit::of_with_styles(&sheet_bound, &book, &unlocks);
    let eval_bound = site
        .eval_for_kit(
            SimId(1),
            Some(Style::Strong),
            bound_set_num,
            Move::A_TL2BR,
            0,
            &kit_bound,
        )
        .expect("bound+unlock applies once");
    assert_eq!(eval_bound.damage_permille, 1400);
}

#[test]
fn move_actors_cycles_desann_and_tavion_in_live_world() {
    approved_tests::init_stage_plugins();
    use sim::buttons;
    use sim::combat::saber::styles::{ModStyle, ModStyles, Who};
    use sim::hooks::{HookKey, MoveMod};
    use sim::{Command, Seat, SimWorld, StepReason, TickInput, WorldConfig};

    const DESANN_FEAT: u16 = 300;
    const TAVION_FEAT: u16 = 301;

    let mod_styles = ModStyles::of([
        ModStyle {
            id: "desann".into(),
            base: Style::Desann,
            skeleton: String::new(),
            moves: MoveMod::default(),
            who: Who::default(),
            key: HookKey {
                priority: 0,
                mod_index: 0,
                entry: 0,
            },
            unlock_feat_rows: vec![DESANN_FEAT],
            display_name: None,
            hud_color: None,
        },
        ModStyle {
            id: "tavion".into(),
            base: Style::Tavion,
            skeleton: String::new(),
            moves: MoveMod::default(),
            who: Who::default(),
            key: HookKey {
                priority: 0,
                mod_index: 0,
                entry: 1,
            },
            unlock_feat_rows: vec![TAVION_FEAT],
            display_name: None,
            hud_color: None,
        },
    ]);

    let level = approved_tests::arena().with_styles(&mod_styles);
    let mut world = SimWorld::new(WorldConfig::one_seat(), level.clone()).expect("arena builds");

    // Equip a single lightsaber + Desann/Tavion feats on seat 0 via snapshot restore.
    let mut snap = world.snapshot();
    {
        let player = snap
            .entities
            .iter_mut()
            .find(|e| e.fighter.is_some())
            .expect("arena has player");
        let mut sheet = Sheet::dev_jedi();
        sheet.weapons[1] = None;
        sheet.feats.insert(DESANN_FEAT);
        sheet.feats.insert(TAVION_FEAT);
        player.sheet = Some(sheet);
        let fighter = player.fighter.as_mut().expect("player has fighter");
        fighter.saber.on = true;
        fighter.saber.style = Some(Style::Medium);
    }
    world.restore_from(&snap, &level).expect("restore snapshot");

    // Cycle styles via real `move_actors` steps (`buttons::SABER_STYLE` rising edge).
    let mut seen_styles = Vec::new();
    let mut tick = snap.tick;
    for _ in 0..8 {
        tick += 1;
        let press = Command {
            buttons: buttons::SABER_STYLE,
            ..Command::default()
        };
        let mut input = TickInput::default();
        input.insert(Seat(0), press);
        world.advance_only(tick, &input, 8, StepReason::Authority);
        // Release and step a few ticks so any style switch settles.
        let idle = TickInput::default();
        for _ in 0..6 {
            tick += 1;
            world.advance_only(tick, &idle, 8, StepReason::Authority);
        }
        let s = world.snapshot();
        let fighter = s
            .entities
            .iter()
            .find_map(|e| e.fighter.as_ref())
            .expect("player fighter");
        if let Some(style) = fighter.saber.queued.or(fighter.saber.style) {
            seen_styles.push(style);
        }
    }
    assert!(
        seen_styles.contains(&Style::Desann),
        "live move_actors must cycle into Style::Desann; saw {seen_styles:?}"
    );
    assert!(
        seen_styles.contains(&Style::Tavion),
        "live move_actors must cycle into Style::Tavion; saw {seen_styles:?}"
    );
}
