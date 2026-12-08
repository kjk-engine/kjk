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
    assert_eq!(Style::Desann.spec().anim_base, Anim::BOTH_A4_T__B_);
    assert_eq!(Style::Tavion.spec().anim_base, Anim::BOTH_A5_T__B_);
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
    assert!(sim::combat::saber::duel::heavy(Style::Strong));
    assert!(sim::combat::saber::duel::heavy(Style::Desann));
    assert!(!sim::combat::saber::duel::heavy(Style::Tavion));
    assert!(sim::combat::saber::duel::heavy_wear(Style::Desann));
    assert!(sim::combat::saber::duel::heavy_wear(Style::Tavion));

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
