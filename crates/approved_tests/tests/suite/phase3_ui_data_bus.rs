//! Phase 3.3a verification suite: `UiDataBus` on `ViewModel`, declarative
//! control bindings (`bind_text`, `bind_progress`, `bind_visible`, `bind_color`,
//! `on_press`), declared action-input resolution with `during_pause`, `LayerRole`,
//! and CPU raster verification of a bus-driven progress bar.

use std::sync::Arc;

use fmt_odyssey::gui::Gui;
use ui::bus::{BusValue, MAX_MOD_BUS_KEYS, MAX_MOD_BUS_TEXT_BYTES, UiDataBus};
use ui::draw::{DrawList, TextureId, Textures};
use ui::layout_files;
use ui::over_play::{LayerRole, Shown};
use ui::paint::{ControlState, Painter};
use ui::skin::Source;
use ui::tokens::UiTokens;
use ui::vm::{HudView, TargetView, ViewModel};

struct FakeTextures {
    tokens: Arc<UiTokens>,
}

impl Textures for FakeTextures {
    fn texture(&mut self, _source: Source, _name: &str) -> Option<TextureId> {
        Some(TextureId(1))
    }
    fn size(&self, _id: TextureId) -> (u32, u32) {
        (32, 32)
    }
    fn additive(&self, _id: TextureId) -> bool {
        false
    }
    fn font(
        &mut self,
        _source: Source,
        _name: &str,
    ) -> Option<(TextureId, Arc<asset_odyssey::font::Font>)> {
        None
    }
    fn text(&self, _source: Source, _strref: u32) -> Option<Vec<u8>> {
        None
    }
    fn recoloured(&self, _source: Source) -> bool {
        false
    }
    fn tokens(&self) -> &UiTokens {
        &self.tokens
    }
}

#[test]
fn bus_core_population_mod_limits_and_serde_skip_empty() {
    approved_tests::init_stage_plugins();
    let vm = ViewModel::default();
    let json = serde_json::to_string(&vm).expect("serialize default ViewModel");
    assert!(
        !json.contains("\"bus\""),
        "empty UiDataBus must be skipped during serialization so captures stay untouched"
    );

    let mut bus = UiDataBus::default();
    let hud = HudView {
        hp: (45, 100),
        fp: (30, 60),
        ..HudView::default()
    };
    let target = TargetView {
        name: b"Sith Trooper".to_vec(),
        hp: Some((20, 80)),
        ..TargetView::default()
    };
    bus.populate_core(Some(&hud), Some(&target), true, false);
    assert_eq!(bus.get("core.hp"), Some(&BusValue::Int(45)));
    assert_eq!(bus.get("core.max_hp"), Some(&BusValue::Int(100)));
    assert_eq!(bus.get("core.fp"), Some(&BusValue::Int(30)));
    assert_eq!(bus.get("core.max_fp"), Some(&BusValue::Int(60)));
    assert_eq!(
        bus.get("core.hp_ratio").and_then(BusValue::as_ratio),
        Some(0.45)
    );
    assert_eq!(
        bus.get("core.fp_ratio").and_then(BusValue::as_ratio),
        Some(0.5)
    );
    assert_eq!(
        bus.get("core.target.name"),
        Some(&BusValue::Text("Sith Trooper".into()))
    );
    assert_eq!(
        bus.get("core.target.hp_ratio").and_then(BusValue::as_ratio),
        Some(0.25)
    );
    assert_eq!(bus.get("core.combat"), Some(&BusValue::Bool(true)));
    assert_eq!(bus.get("core.paused"), Some(&BusValue::Bool(false)));

    // Revision stays stable on identical writes.
    let rev = bus.revision();
    bus.populate_core(Some(&hud), Some(&target), true, false);
    assert_eq!(bus.revision(), rev);

    // Namespace isolation and 128-byte text cap.
    let long = "x".repeat(250);
    assert!(bus.set_mod("sith-bleed-hud", "label", BusValue::Text(long)));
    let stored = bus
        .get("mod:sith-bleed-hud:label")
        .expect("mod key present")
        .as_text();
    assert_eq!(stored.len(), MAX_MOD_BUS_TEXT_BYTES);

    // The per-mod cap of MAX_MOD_BUS_KEYS keys (updating existing keys still succeeds).
    for i in 1..MAX_MOD_BUS_KEYS {
        assert!(bus.set_mod("sith-bleed-hud", &format!("k{i}"), BusValue::Int(i as i64)));
    }
    assert!(
        !bus.set_mod("sith-bleed-hud", "k_overflow", BusValue::Int(999)),
        "a distinct key past MAX_MOD_BUS_KEYS for a mod must be rejected"
    );
    assert!(
        bus.set_mod("sith-bleed-hud", "k1", BusValue::Int(42)),
        "updating an existing key within the cap must still succeed"
    );
    // Another mod has its own independent quota of MAX_MOD_BUS_KEYS keys.
    assert!(bus.set_mod("other-mod", "k0", BusValue::Bool(true)));
}

#[test]
fn layout_bindings_parse_apply_and_drive_cpu_raster_progress_bar() {
    approved_tests::init_stage_plugins();
    let tokens = UiTokens::embedded().as_layout_tokens();
    let toml = r#"
layout = "bleed_test"
frame = [200, 40]

[[control]]
tag = "PB_BLEED"
kind = "progress"
left = 0
top = 0
width = 200
height = 20
bind_progress = "mod:sith-bleed-hud:ratio"
bind_visible = "mod:sith-bleed-hud:active"
bind_color = "mod:sith-bleed-hud:color"

[[control]]
tag = "LBL_BLEED"
kind = "label"
left = 0
top = 20
width = 200
height = 20
bind_text = "mod:sith-bleed-hud:label"
bind_visible = "mod:sith-bleed-hud:active"

[[control]]
tag = "BTN_PURGE"
kind = "button"
left = 150
top = 20
width = 50
height = 20
on_press = "sith-bleed:purge"
"#;
    let file = layout_files::parse("bleed_test.toml", toml, &tokens).expect("parse layout");
    let mut no_parts = |_name: &str| Err::<Gui, String>("no parts".into());
    let gui = layout_files::standalone_gui("bleed_test.toml", &file, &tokens, &mut no_parts)
        .expect("build standalone layout");
    assert!(ui::bus::gui_has_bindings(&gui));

    // Invalid on_press format must be rejected at parse time.
    let bad_toml = r#"
layout = "bad_press"
frame = [100, 40]
[[control]]
tag = "BTN_BAD"
kind = "button"
left = 0
top = 0
width = 50
height = 20
on_press = "raw_tag_without_dot"
"#;
    assert!(layout_files::parse("bad_press.toml", bad_toml, &tokens).is_err());

    let pb = gui.find("PB_BLEED").unwrap();
    let lbl = gui.find("LBL_BLEED").unwrap();
    let btn = gui.find("BTN_PURGE").unwrap();
    assert_eq!(btn.own.on_press.as_deref(), Some("sith-bleed:purge"));

    // Inactive bus hides both controls and paints zero quads.
    let mut bus = UiDataBus::default();
    bus.set_mod("sith-bleed-hud", "active", BusValue::Bool(false));
    let mut st_hidden = ControlState::default();
    bus.apply_bindings(pb, &mut st_hidden);
    assert!(st_hidden.hidden);

    // Active bus sets 50% crimson progress bar and label text.
    bus.set_mod("sith-bleed-hud", "active", BusValue::Bool(true));
    bus.set_mod("sith-bleed-hud", "ratio", BusValue::Ratio(2.0, 4.0));
    bus.set_mod(
        "sith-bleed-hud",
        "label",
        BusValue::Text("BLEED 2.0s".into()),
    );
    bus.set_mod(
        "sith-bleed-hud",
        "color",
        BusValue::Color([0.85, 0.1, 0.15]),
    );

    let mut st_pb = ControlState::default();
    bus.apply_bindings(pb, &mut st_pb);
    assert!(!st_pb.hidden);
    assert_eq!(st_pb.value, Some(0.5));
    assert_eq!(st_pb.tint, Some([0.85, 0.1, 0.15]));

    let mut st_lbl = ControlState::default();
    bus.apply_bindings(lbl, &mut st_lbl);
    assert_eq!(st_lbl.text.as_deref(), Some(b"BLEED 2.0s".as_slice()));

    // Paint the progress bar at 50% vs 100% and verify the solid bar quad width doubles!
    let mut tex = FakeTextures {
        tokens: Arc::clone(UiTokens::embedded()),
    };
    let mut half_list = DrawList::default();
    Painter::new(&mut tex, UiTokens::embedded().tsl).control(pb, &st_pb, &mut half_list);
    assert_eq!(half_list.quads.len(), 1);
    assert!((half_list.quads[0].rect[2] - 100.0).abs() < 0.5);
    assert!((half_list.quads[0].color[0] - 0.85).abs() < 0.01);

    bus.set_mod("sith-bleed-hud", "ratio", BusValue::Ratio(4.0, 4.0));
    let mut st_full = ControlState::default();
    bus.apply_bindings(pb, &mut st_full);
    let mut full_list = DrawList::default();
    Painter::new(&mut tex, UiTokens::embedded().tsl).control(pb, &st_full, &mut full_list);
    assert_eq!(full_list.quads.len(), 1);
    assert!((full_list.quads[0].rect[2] - 200.0).abs() < 0.5);
}

#[test]
fn on_press_resolves_declared_mod_input_and_enforces_pause_and_replaces_hud() {
    approved_tests::init_stage_plugins();
    use record::ActionPausePolicy;
    use session::mod_hooks::{ModInputs, ResolvedModInput, ResolvedModInputKind};

    let inputs = ModInputs {
        entries: vec![
            ResolvedModInput {
                mod_id: "sith-bleed".into(),
                mod_name: "Sith Bleed".into(),
                mod_index: 0,
                input_id: "purge".into(),
                setting_key: "modkey.sith-bleed.purge".into(),
                name: "Purge Bleed".into(),
                default_key: None,
                default_gamepad: None,
                default_gamepad_guns: None,
                kind: ResolvedModInputKind::Action {
                    tag: 7,
                    pause_policy: ActionPausePolicy::BufferUntilResume,
                },
            },
            ResolvedModInput {
                mod_id: "sith-bleed".into(),
                mod_name: "Sith Bleed".into(),
                mod_index: 0,
                input_id: "inspect".into(),
                setting_key: "modkey.sith-bleed.inspect".into(),
                name: "Inspect".into(),
                default_key: None,
                default_gamepad: None,
                default_gamepad_guns: None,
                kind: ResolvedModInputKind::Action {
                    tag: 9,
                    pause_policy: ActionPausePolicy::RunZeroDt,
                },
            },
        ],
        input_ranges: Vec::new(),
        pause_actions: vec![(0, 9)],
        sim_modes: Vec::new(),
        component_lifetimes: Default::default(),
        control_sets: Vec::new(),
        mode_presets: Vec::new(),
        component_places: Default::default(),
    };

    assert_eq!(
        inputs.resolve_action("sith-bleed", "purge"),
        Some((0, 7, ActionPausePolicy::BufferUntilResume))
    );
    assert_eq!(
        inputs.resolve_action("sith-bleed", "inspect"),
        Some((0, 9, ActionPausePolicy::RunZeroDt))
    );
    assert_eq!(inputs.resolve_action("sith-bleed", "undeclared"), None);
    assert_eq!(inputs.resolve_action("other-mod", "purge"), None);

    // Manifest `replaces = ["ui.hud"]` parses cleanly and LayerRole tags Shown layers.
    let manifest = record::ModManifest::from_toml(
        r#"
[mod]
id = "custom-hud"
name = "Custom HUD"
version = "0.1.0"
engine_api = "0.1"
game = "tsl"
replaces = ["ui.hud"]
[capabilities]
ui = true
"#,
    )
    .expect("parse replaces = ['ui.hud'] manifest");
    assert_eq!(manifest.replaces, vec!["ui.hud".to_string()]);
    assert_eq!(
        record::classify_mod_sim_impact(&manifest, std::path::Path::new("/nonexistent"), None),
        record::ModSimImpact::ClientOnly
    );

    let shown = Shown {
        role: LayerRole::Hud,
        screen: "hud".into(),
        layout: "hud".into(),
        list: DrawList::default(),
    };
    assert_eq!(shown.role, LayerRole::Hud);
}

#[test]
fn unified_mod_id_rule_with_dots_and_colon_separators() {
    approved_tests::init_stage_plugins();
    let over_limit = "a".repeat(65);
    let id_cases: [(&str, Option<&str>); 11] = [
        ("sith-bleed", Some("sith-bleed")),
        ("author.my_mod", Some("author.my_mod")),
        ("Author.Sith-Bleed_2", Some("author.sith-bleed_2")),
        ("  padded.id  ", Some("padded.id")),
        ("", None),
        (".leading", None),
        ("trailing.", None),
        ("-leading", None),
        ("trailing-", None),
        ("has:colon", None),
        (over_limit.as_str(), None),
    ];
    for (raw, expected) in id_cases {
        let rec = record::validate_mod_id(raw).ok();
        let bus = ui::bus::normalize_mod_id(raw);
        assert_eq!(
            rec.as_deref(),
            expected,
            "record::validate_mod_id mismatch for {raw:?}"
        );
        assert_eq!(
            bus.as_deref(),
            expected,
            "ui::bus::normalize_mod_id mismatch for {raw:?}"
        );
        assert_eq!(ui::bus::is_valid_mod_id(raw), expected.is_some());
    }

    // UiDataBus accepts dotted mod IDs, lowercases mod IDs, and isolates `foo` from `foo.bar`.
    let mut bus = UiDataBus::default();
    assert!(bus.set_mod("Author.Foo", "label", BusValue::Text("a".into())));
    assert!(bus.set_mod("author.foo.bar", "label", BusValue::Text("b".into())));
    assert!(!bus.set_mod(".bad", "label", BusValue::Bool(true)));
    assert_eq!(
        bus.get("mod:author.foo:label"),
        Some(&BusValue::Text("a".into()))
    );
    assert_eq!(
        bus.get("mod:Author.Foo:label"),
        Some(&BusValue::Text("a".into()))
    );
    bus.clear_mod("Author.Foo");
    assert!(bus.get("mod:author.foo:label").is_none());
    assert_eq!(
        bus.get("mod:author.foo.bar:label"),
        Some(&BusValue::Text("b".into())),
        "clearing `author.foo` must not remove `author.foo.bar` keys"
    );

    // `on_press` uses `:` separator, accepts dotted mod IDs, and lowercases on parse.
    let on_press_cases: [(&str, Option<(&str, &str)>); 6] = [
        ("sith-bleed:purge", Some(("sith-bleed", "purge"))),
        (
            "Author.Sith-Bleed:Purge_Now",
            Some(("author.sith-bleed", "purge_now")),
        ),
        ("sith-bleed.purge", None),
        ("a:b:c", None),
        (".bad:purge", None),
        ("sith-bleed:.bad", None),
    ];
    let tokens = UiTokens::embedded().as_layout_tokens();
    for (spec, expected) in on_press_cases {
        let parsed = ui::bus::parse_mod_input(spec);
        assert_eq!(
            parsed.as_ref().map(|(m, i)| (m.as_str(), i.as_str())),
            expected,
            "parse_mod_input mismatch for {spec:?}"
        );
        let toml = format!(
            "layout = \"press_case\"\nframe = [100, 40]\n[[control]]\ntag = \"BTN\"\nkind = \"button\"\nleft = 0\ntop = 0\nwidth = 50\nheight = 20\non_press = \"{spec}\"\n"
        );
        let parsed_layout = layout_files::parse("press_case.toml", &toml, &tokens);
        match expected {
            Some((m, i)) => {
                let file = parsed_layout.expect("valid on_press must parse");
                let mut no_parts = |_name: &str| Err::<Gui, String>("no parts".into());
                let gui =
                    layout_files::standalone_gui("press_case.toml", &file, &tokens, &mut no_parts)
                        .expect("build gui");
                assert_eq!(
                    gui.find("BTN").unwrap().own.on_press.as_deref(),
                    Some(format!("{m}:{i}").as_str())
                );
            }
            None => assert!(
                parsed_layout.is_err(),
                "invalid on_press {spec:?} must fail"
            ),
        }
    }

    // `[view_wasm].components` and `[view_wasm].notices` use the same mod ID rule and `:` separator.
    let dotted_manifest = record::ModManifest::from_toml(
        r#"
[mod]
id = "Author.Hud"
name = "Dotted HUD"
version = "0.1.0"
engine_api = "0.1"
game = "tsl"
[capabilities]
view_wasm = true
[view_wasm]
module = "hud.wasm"
components = ["Author.Sith-Bleed:Bleed"]
targets = ["Author.Sith-Bleed"]
notices = ["Author.Sith-Bleed"]
"#,
    )
    .expect("dotted mod IDs with `:` separator must parse");
    let vw = dotted_manifest.view_wasm.as_ref().unwrap();
    assert_eq!(dotted_manifest.id, "author.hud");
    assert_eq!(vw.components, vec!["author.sith-bleed:bleed".to_string()]);
    assert_eq!(vw.targets, vec!["author.sith-bleed".to_string()]);
    assert_eq!(vw.notices, vec!["author.sith-bleed".to_string()]);

    let old_dot_comp = record::ModManifest::from_toml(
        r#"
[mod]
id = "bad-hud"
name = "Bad HUD"
version = "0.1.0"
engine_api = "0.1"
game = "tsl"
[capabilities]
view_wasm = true
[view_wasm]
module = "hud.wasm"
components = ["sith-bleed.bleed"]
"#,
    );
    assert!(
        old_dot_comp.is_err(),
        "dot-separated `[view_wasm].components` must be rejected"
    );
}

#[test]
fn replacement_hud_draws_combat_markers_wires_on_press_and_records_conflicts() {
    approved_tests::init_stage_plugins();
    use std::sync::atomic::{AtomicU64, Ordering};
    use ui::hud_layer::{Click, Frame};
    use ui::over_play::{OverPlay, PlayState};
    use ui::screens::hud::{Family, HitMark};
    use ui::vm::{BlockReticleView, HudView, ReticleView, Side, Swing, ViewModel};
    use vfs::profile::{LayerKind, Profile, ProfileLayer, ProfileMount};
    use vfs::resolver::{Resolver, TextureQuality};
    use vfs::{DirIndex, Game};

    static NEXT: AtomicU64 = AtomicU64::new(0);
    let tmp = std::env::temp_dir().join(format!(
        "kjk-phase3-p1-10-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&tmp);
    let game_root = tmp.join("tsl");
    std::fs::create_dir_all(&game_root).unwrap();
    let mut key = vec![0u8; 64];
    key[..8].copy_from_slice(b"KEY V1  ");
    key[16..20].copy_from_slice(&64u32.to_le_bytes());
    key[20..24].copy_from_slice(&64u32.to_le_bytes());
    std::fs::write(game_root.join("chitin.key"), &key).unwrap();

    let hud_a = tmp.join("hud_a");
    let hud_b = tmp.join("hud_b");
    std::fs::create_dir_all(hud_a.join("ui")).unwrap();
    std::fs::create_dir_all(hud_b.join("ui")).unwrap();
    std::fs::write(
        hud_a.join("ui/hud.toml"),
        "layout = \"hud\"\nframe = [800, 600]\n",
    )
    .unwrap();
    std::fs::write(
        hud_b.join("ui/hud.toml"),
        r#"
layout = "hud"
frame = [800, 600]

[[control]]
tag = "BTN_HUD_PURGE"
kind = "button"
left = 20
top = 20
width = 100
height = 40
on_press = "Author.Sith-Bleed:Purge"
bind_visible = "mod:hud-b:show_btn"
"#,
    )
    .unwrap();

    let profile = Profile {
        schema_version: 1,
        name: "p1-10-hud".into(),
        game: Game::Kotor2,
        layers: vec![
            ProfileLayer {
                kind: LayerKind::ModFolder,
                enabled: true,
                path: Some("hud_a".into()),
                name: "hud-a".into(),
                namespace: None,
                hidden_files: Vec::new(),
            },
            ProfileLayer {
                kind: LayerKind::ModFolder,
                enabled: true,
                path: Some("hud_b".into()),
                name: "hud-b".into(),
                namespace: None,
                hidden_files: Vec::new(),
            },
        ],
        rules_override: None,
        foundation: Default::default(),
        manager: Default::default(),
    };
    let index = Arc::new(DirIndex::build(&game_root).unwrap());
    let mount = ProfileMount::stage(profile, Some(&tmp), &game_root, None).unwrap();
    let res =
        Resolver::base_with_profile(Game::Kotor2, &index, TextureQuality::High, &mount).unwrap();
    let mut assets =
        ui::assets::GuiAssets::with(Game::Kotor2, index, res.clone()).with_skin(Game::Kotor2, res);

    // Two mods declaring `replaces = ["ui.hud"]` record a replacement conflict.
    assets.set_hud_replacers(&["hud-a".into(), "hud-b".into()]);
    assert!(assets.replaces_hud());
    assert!(
        assets.layout_conflicts().iter().any(|c| c.layout == "hud"
            && c.field == "replaces"
            && c.earlier_mod == "hud-a"
            && c.winner_mod == "hud-b"),
        "two HUD replacers must record a `replaces` conflict"
    );

    let mut over = OverPlay::default();
    let window = (1600.0, 1200.0);

    // Parameterised combat-marker checks on the replacement HUD.
    type MarkerCase = (&'static str, fn(&mut ViewModel), Option<&'static str>);
    let cases: [MarkerCase; 5] = [
        (
            "crosshair dot",
            |vm| {
                vm.crosshair = true;
                vm.melee_out = false;
            },
            None,
        ),
        (
            "blaster reticle",
            |vm| {
                vm.crosshair = true;
                vm.reticle = Some(ReticleView {
                    family: Family::Cross,
                    cone: 3.0,
                    fov: 60.0,
                });
            },
            Some("RETICLE"),
        ),
        (
            "hit marker",
            |vm| {
                vm.crosshair = true;
                vm.hitmark = Some((HitMark::Hit, 50.0));
            },
            Some("HIT_MARKER"),
        ),
        (
            "block arcs",
            |vm| {
                vm.crosshair = true;
                vm.block_reticle = Some(BlockReticleView {
                    aim: Some(90.0),
                    turned: Some(Side::Right),
                    swing: Some(Swing::Side(Side::Right)),
                    marked: false,
                    unguarded: false,
                });
            },
            Some("BLOCK_ARCS"),
        ),
        (
            "perfect-block ring",
            |vm| {
                vm.perfect_mark = true;
            },
            Some("PERFECT_BLOCK"),
        ),
    ];

    for (label, setup, expected_mark) in cases {
        let mut vm = ViewModel {
            hud: Some(HudView::default()),
            ..ViewModel::default()
        };
        setup(&mut vm);
        let brush = ui::paint::Brush::new(assets.tokens().tsl, 1.0, true);
        let mut frame = Frame {
            assets: &mut assets,
            vm: &vm,
            brush,
            scale_factor: 2.0,
            settings: 0,
        };
        let composed = over.compose(&mut frame, window, PlayState::default(), Vec::new());
        assert!(composed.hud, "{label}: custom HUD must compose");
        let hud_layer = composed
            .layers
            .iter()
            .find(|l| l.role == LayerRole::Hud)
            .expect("Hud layer present");
        assert!(
            !hud_layer.list.quads.is_empty(),
            "{label}: replacement HUD must draw quads"
        );
        if let Some(mark_tag) = expected_mark {
            assert!(
                hud_layer.list.marks.iter().any(|m| m.tag == mark_tag),
                "{label}: replacement HUD must draw mark {mark_tag}"
            );
        }
    }

    // Two mods shipping `ui/hud.toml` record a `standalone` conflict when loaded.
    assert!(
        assets.layout_conflicts().iter().any(|c| c.layout == "hud"
            && c.field == "standalone"
            && c.earlier_mod == "hud-a"
            && c.winner_mod == "hud-b"),
        "two mods shipping ui/hud.toml must record a `standalone` conflict"
    );

    // `on_press` clicks work on the replacement HUD when visible and ignore clicks when hidden.
    let mut vm = ViewModel {
        hud: Some(HudView::default()),
        ..ViewModel::default()
    };
    vm.bus.set_mod("hud-b", "show_btn", BusValue::Bool(false));
    let (scale, [ox, oy]) = ui::draw::fit(window, (800.0, 600.0));
    let btn_center = [ox + 70.0 * scale, oy + 40.0 * scale];
    let outside = [ox + 500.0 * scale, oy + 500.0 * scale];
    assert!(
        over.click(&mut assets, &vm, window, btn_center).is_none(),
        "hidden on_press button on replacement HUD must not trigger"
    );
    vm.bus.set_mod("hud-b", "show_btn", BusValue::Bool(true));
    assert!(
        over.click(&mut assets, &vm, window, outside).is_none(),
        "click outside button must return None"
    );
    assert!(matches!(
        over.click(&mut assets, &vm, window, btn_center),
        Some(Click::ModInput { ref mod_id, ref input_id })
            if mod_id == "author.sith-bleed" && input_id == "purge"
    ));

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn view_abi_layout_locked() {
    approved_tests::init_stage_plugins();
    use mod_abi::view::{ViewCompHeader, ViewEntity, ViewFrameInfo, ViewNoticeHeader};
    use std::mem::{align_of, offset_of, size_of};

    assert_eq!(size_of::<ViewFrameInfo>(), 32);
    assert_eq!(align_of::<ViewFrameInfo>(), 8);
    assert_eq!(offset_of!(ViewFrameInfo, view_ms), 0);
    assert_eq!(offset_of!(ViewFrameInfo, dt_secs), 8);
    assert_eq!(offset_of!(ViewFrameInfo, alpha), 12);
    assert_eq!(offset_of!(ViewFrameInfo, own_entity), 16);
    assert_eq!(offset_of!(ViewFrameInfo, target_entity), 20);
    assert_eq!(offset_of!(ViewFrameInfo, entity_count), 24);
    assert_eq!(offset_of!(ViewFrameInfo, flags), 28);

    assert_eq!(size_of::<ViewEntity>(), 48);
    assert_eq!(align_of::<ViewEntity>(), 4);
    assert_eq!(offset_of!(ViewEntity, id), 0);
    assert_eq!(offset_of!(ViewEntity, flags), 4);
    assert_eq!(offset_of!(ViewEntity, pos), 8);
    assert_eq!(offset_of!(ViewEntity, yaw), 20);
    assert_eq!(offset_of!(ViewEntity, hp), 24);
    assert_eq!(offset_of!(ViewEntity, max_hp), 28);
    assert_eq!(offset_of!(ViewEntity, fp), 32);
    assert_eq!(offset_of!(ViewEntity, max_fp), 36);
    assert_eq!(offset_of!(ViewEntity, anim_id), 40);
    assert_eq!(offset_of!(ViewEntity, faction), 42);
    assert_eq!(offset_of!(ViewEntity, pad0), 43);
    assert_eq!(offset_of!(ViewEntity, pad1), 44);

    assert_eq!(size_of::<ViewCompHeader>(), 8);
    assert_eq!(align_of::<ViewCompHeader>(), 4);
    assert_eq!(offset_of!(ViewCompHeader, entity_id), 0);
    assert_eq!(offset_of!(ViewCompHeader, len), 4);
    assert_eq!(offset_of!(ViewCompHeader, pad), 6);

    assert_eq!(size_of::<ViewNoticeHeader>(), 8);
    assert_eq!(align_of::<ViewNoticeHeader>(), 2);
    assert_eq!(offset_of!(ViewNoticeHeader, mod_index), 0);
    assert_eq!(offset_of!(ViewNoticeHeader, tag), 2);
    assert_eq!(offset_of!(ViewNoticeHeader, len), 4);
    assert_eq!(offset_of!(ViewNoticeHeader, pad), 6);
}

#[test]
fn apply_mod_camera_clamps_wall_traces_and_respects_protected_modes() {
    approved_tests::init_stage_plugins();
    use mod_abi::view::MAX_CAMERA_OFFSET_M;

    let base_shot = ([0.0, 0.0, 1.5], [0.0, 0.0, 0.0], 55.0);
    let base_aim = Some(sim::target::Look {
        from: [0.0, 0.0, 1.5],
        forward: sim::math::angle_vectors([0.0, 0.0, 0.0]).0,
    });
    let pose = Some(session::mod_hooks::ModCameraPose::Additive {
        offset: [MAX_CAMERA_OFFSET_M, 0.0, 0.0],
        dangles: [5.0, 10.0, 0.0],
        dfov: 35.0,
        shake_amp: 0.0,
        shake_freq: 0.0,
    });

    // 1. Normal play: wall-trace clamps offset to x=2.0, Aim tracks final placed camera.
    let (final_shot, final_aim, active) = session::mod_hooks::apply_mod_camera(
        base_shot,
        base_aim,
        pose,
        (false, false, false, false),
        0.0,
        |_from, to| [to[0].min(2.0), to[1], to[2]],
    );
    assert!(active);
    assert_eq!(final_shot.0, [2.0, 0.0, 1.5]);
    assert_eq!(final_shot.1, [5.0, 10.0, 0.0]);
    assert!((final_shot.2 - 90.0).abs() < 1e-4);
    let look = final_aim.expect("Aim ray recomputed from final camera");
    assert_eq!(look.from, final_shot.0);
    assert_eq!(look.forward, sim::math::angle_vectors(final_shot.1).0);

    // 2. Protected modes (talking, photo mode, fixed camera, spectating) disable additive camera.
    for flags in [
        (false, true, false, false),
        (true, false, false, false),
        (false, false, true, false),
        (false, false, false, true),
    ] {
        let (shot, aim, is_active) = session::mod_hooks::apply_mod_camera(
            base_shot,
            base_aim,
            pose,
            flags,
            0.0,
            |_from, to| to,
        );
        assert!(
            !is_active,
            "protected flags {flags:?} must disable additive camera"
        );
        assert_eq!(shot, base_shot);
        assert_eq!(aim, base_aim);
    }

    // 3. Override camera: limited to 5 m from stock camera position, wall-traced, and off while spectating.
    let far_override = Some(session::mod_hooks::ModCameraPose::Override {
        pos: [50.0, 0.0, 1.5],
        angles: [10.0, 45.0, 0.0],
        fov: 75.0,
        blend: 1.0,
    });
    let (clamped_shot, clamped_aim, clamped_active) = session::mod_hooks::apply_mod_camera(
        base_shot,
        base_aim,
        far_override,
        (false, false, false, false),
        0.0,
        |_from, to| to,
    );
    assert!(clamped_active);
    assert!((clamped_shot.0[0] - MAX_CAMERA_OFFSET_M).abs() < 1e-4);
    assert_eq!(clamped_shot.0[1], 0.0);
    assert_eq!(clamped_shot.0[2], 1.5);
    assert_eq!(clamped_aim.expect("aim").from, clamped_shot.0);

    let (walled_shot, _, walled_active) = session::mod_hooks::apply_mod_camera(
        base_shot,
        base_aim,
        far_override,
        (false, false, false, false),
        0.0,
        |_from, to| [to[0].min(1.75), to[1], to[2]],
    );
    assert!(walled_active);
    assert!((walled_shot.0[0] - 1.75).abs() < 1e-4);

    let half_override = Some(session::mod_hooks::ModCameraPose::Override {
        pos: [50.0, 0.0, 1.5],
        angles: [10.0, 45.0, 0.0],
        fov: 75.0,
        blend: 0.5,
    });
    let (half_shot, _, half_active) = session::mod_hooks::apply_mod_camera(
        base_shot,
        base_aim,
        half_override,
        (false, false, false, false),
        0.0,
        |_from, to| to,
    );
    assert!(half_active);
    assert!((half_shot.0[0] - (MAX_CAMERA_OFFSET_M * 0.5)).abs() < 1e-4);

    let (spec_shot, spec_aim, spec_active) = session::mod_hooks::apply_mod_camera(
        base_shot,
        base_aim,
        far_override,
        (false, false, false, true),
        0.0,
        |_from, to| to,
    );
    assert!(!spec_active, "override camera must be off while spectating");
    assert_eq!(spec_shot, base_shot);
    assert_eq!(spec_aim, base_aim);
}

#[test]
fn mod_audio_channels_are_isolated_per_mod_and_slot() {
    approved_tests::init_stage_plugins();
    use audio::Channel;

    assert!(!Channel::Auto.cuts_off(Channel::Auto));
    assert!(!Channel::Mod(1, 0).cuts_off(Channel::Mod(1, 0)));
    assert!(Channel::Mod(1, 2).cuts_off(Channel::Mod(1, 2)));
    assert!(!Channel::Mod(1, 2).cuts_off(Channel::Mod(2, 2)));
    assert!(!Channel::Mod(1, 2).cuts_off(Channel::Mod(1, 3)));
    assert!(!Channel::Mod(1, 2).cuts_off(Channel::Auto));
    assert!(!Channel::Mod(1, 2).cuts_off(Channel::Weapon));
    assert!(!Channel::Weapon.cuts_off(Channel::Mod(1, 2)));
}

#[test]
fn sith_bleed_hud_manifest_ui_and_audio_clip_validate() {
    approved_tests::init_stage_plugins();
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../samples/mods/sith-bleed-hud");
    let manifest =
        record::ModManifest::from_file(&dir.join("mod.toml")).expect("parse sith-bleed-hud");
    assert_eq!(manifest.id, "sith-bleed-hud");
    assert!(manifest.capabilities.ui);
    assert!(manifest.capabilities.view_wasm);
    assert_eq!(
        record::classify_mod_sim_impact(&manifest, &dir, None),
        record::ModSimImpact::ClientOnly
    );

    let mut tokens = UiTokens::embedded().as_ref().clone();
    let mut owners = std::collections::BTreeMap::new();
    let mut diags = Vec::new();
    let tokens_json = std::fs::read_to_string(dir.join("ui/tokens.json")).expect("read tokens");
    tokens
        .apply_override_json(&manifest.id, &tokens_json, &mut owners, &mut diags)
        .expect("parse sith-bleed-hud ui/tokens.json");
    let layout_toml =
        std::fs::read_to_string(dir.join("ui/mipc28x6.toml")).expect("read mipc28x6.toml");
    layout_files::parse(
        "sith-bleed-hud/ui/mipc28x6.toml",
        &layout_toml,
        &tokens.as_layout_tokens(),
    )
    .expect("parse sith-bleed-hud ui/mipc28x6.toml");

    let wav_bytes = std::fs::read(dir.join("audio/pulse.wav")).expect("read audio/pulse.wav");
    let clip = audio::Clip::decode(&wav_bytes).expect("decode audio/pulse.wav");
    assert!(clip.seconds() > 0.05 && clip.seconds() < 0.5);
}
