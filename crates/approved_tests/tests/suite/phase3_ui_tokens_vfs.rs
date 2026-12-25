//! Phase 3.2 verification suite: runtime `UiTokens` owned by `GuiAssets`,
//! zero global mutation, embedded first-party layouts, unconditional VFS mod
//! `ui/*.toml` layering with `ui.layout_overrides = false`, field-level
//! conflict diagnostics, malformed-file isolation, and delete-then-edit safety.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use fmt_odyssey::gui::{Border, Control, Gui, Kind, Rect, Text};
use ui::draw::{DrawList, TextureId, Textures};
use ui::layout_files::{self, Tokens};
use ui::paint::{ControlState, Painter};
use ui::skin::Source;
use ui::tokens::{TokenDiagnostic, UiTokens};

struct TempDir(PathBuf);
impl TempDir {
    fn new(tag: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("kjk-phase3-ui-{tag}-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write(path: &Path, text: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, text).unwrap();
}

struct FakeTextures {
    tokens: Arc<UiTokens>,
    recolour: bool,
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
        self.recolour
    }
    fn tokens(&self) -> &UiTokens {
        &self.tokens
    }
}

fn stock_gui() -> Gui {
    Gui {
        tag: "TEST_SCREEN".into(),
        extent: Rect {
            left: 0,
            top: 0,
            width: 800,
            height: 600,
        },
        border: None,
        color: None,
        alpha: None,
        controls: vec![Control {
            id: 1,
            parent: -1,
            kind: Kind::Button,
            tag: "BTN_BACK".into(),
            extent: Rect {
                left: 10,
                top: 20,
                width: 120,
                height: 36,
            },
            text: Some(Text {
                font: "fnt_d16x16b".into(),
                text: b"Back".to_vec(),
                color: Some(UiTokens::embedded().tsl_layout.base),
                ..Text::default()
            }),
            border: Some(Border {
                fill: "lbl_back".into(),
                color: Some(UiTokens::embedded().tsl_layout.base),
                ..Border::default()
            }),
            ..Control::default()
        }],
        unread: Vec::new(),
    }
}

#[test]
fn build_rs_generates_no_token_files_and_embedded_layouts_exist() {
    approved_tests::init_stage_plugins();
    let build_rs = include_str!("../../../ui/build.rs");
    assert!(
        !build_rs.contains("tokens.rs") && !build_rs.contains("own_tokens.rs"),
        "crates/ui/build.rs must not generate tokens.rs or own_tokens.rs"
    );
    assert!(layout_files::embedded_layout("layout_test").is_some());
    assert!(layout_files::embedded_layout("kjk:layout_test").is_some());
    assert!(layout_files::embedded_layout("optionsmain").is_some());
}

#[test]
fn runtime_palette_override_changes_painted_pixels_without_global_mutation() {
    approved_tests::init_stage_plugins();
    let embedded = UiTokens::embedded();
    let mut custom = embedded.as_ref().clone();
    let mut owners = BTreeMap::new();
    let mut diags: Vec<TokenDiagnostic> = Vec::new();
    custom
        .apply_override_json(
            "crimson-theme",
            r##"{
                "color": {
                    "k1": {
                        "base": { "$value": "#e01a38" }
                    },
                    "sith-bleed": {
                        "crimson": { "$value": "#c81428" }
                    }
                }
            }"##,
            &mut owners,
            &mut diags,
        )
        .expect("valid mod tokens.json");
    assert!(diags.is_empty());

    // Embedded defaults remain completely untouched (race-free parallel tests).
    assert_ne!(custom.k1.base, embedded.k1.base);
    assert!(custom.colours.contains_key("color.sith-bleed.crimson"));
    assert!(!embedded.colours.contains_key("color.sith-bleed.crimson"));

    // Painting the same control with embedded vs custom tokens produces different colours.
    let gui = stock_gui();
    let ctrl = &gui.controls[0];
    let mut stock_tex = FakeTextures {
        tokens: Arc::clone(embedded),
        recolour: true,
    };
    let mut custom_tex = FakeTextures {
        tokens: Arc::new(custom.clone()),
        recolour: true,
    };
    let mut stock_list = DrawList::default();
    let mut custom_list = DrawList::default();
    Painter::new(&mut stock_tex, embedded.k1).control(
        ctrl,
        &ControlState::default(),
        &mut stock_list,
    );
    Painter::new(&mut custom_tex, custom.k1).control(
        ctrl,
        &ControlState::default(),
        &mut custom_list,
    );
    assert!(!stock_list.quads.is_empty());
    assert_eq!(stock_list.quads.len(), custom_list.quads.len());
    assert_ne!(
        stock_list.quads[0].color, custom_list.quads[0].color,
        "runtime UiTokens override must change painted quad colour"
    );

    // Second mod overriding the same leaf token reports a TokenDiagnostic.
    let mut custom2 = custom;
    custom2
        .apply_override_json(
            "azure-theme",
            r##"{ "color": { "k1": { "base": { "$value": "#1144ee" } } } }"##,
            &mut owners,
            &mut diags,
        )
        .expect("valid second override");
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].token, "color.k1.base");
    assert_eq!(diags[0].earlier_mod, "crimson-theme");
    assert_eq!(diags[0].winner_mod, "azure-theme");
}

#[test]
fn mod_layouts_compose_disjoint_fields_report_conflicts_and_isolate_errors() {
    approved_tests::init_stage_plugins();
    let tmp = TempDir::new("mod_layouts");
    let mod_a = tmp.path().join("mod_a/ui/test_screen.toml");
    let mod_b = tmp.path().join("mod_b/ui/test_screen.toml");
    let mod_bad = tmp.path().join("mod_bad/ui/test_screen.toml");
    let mod_c = tmp.path().join("mod_c/ui/test_screen.toml");

    // Mod A edits `left` only.
    write(
        &mod_a,
        r#"
override = "test_screen"
[[control]]
tag = "BTN_BACK"
left = 44
"#,
    );
    // Mod B edits `width` only (disjoint from `left` -> zero conflicts!).
    write(
        &mod_b,
        r#"
override = "test_screen"
[[control]]
tag = "BTN_BACK"
width = 200
"#,
    );
    // Mod Bad has invalid TOML syntax -> isolated into LayoutError, prior layers stay intact!
    write(&mod_bad, "override = [broken toml");
    // Mod C edits `left` (overlaps Mod A -> LayoutConflict naming both mods, layout, tag, field).
    write(
        &mod_c,
        r#"
override = "test_screen"
[[control]]
tag = "BTN_BACK"
left = 88
"#,
    );

    let tokens: Tokens = UiTokens::embedded().as_layout_tokens();
    let mut gui = stock_gui();
    let mut no_parts = |_name: &str| Err::<Gui, String>("no parts".into());

    // 1. Disjoint layers compose with zero conflicts and zero errors.
    let (conflicts, errors) = layout_files::apply_mod_layers(
        &mut gui,
        "test_screen",
        &[("mod-a", &mod_a), ("mod-b", &mod_b)],
        &tokens,
        &mut no_parts,
    );
    assert!(conflicts.is_empty(), "disjoint edits must not conflict");
    assert!(errors.is_empty(), "valid layers must not error");
    assert_eq!(gui.controls[0].extent.left, 44);
    assert_eq!(gui.controls[0].extent.width, 200);

    // 2. Malformed layer + overlapping layer: bad layer isolated, conflict reported, winner wins!
    let mut gui2 = stock_gui();
    let (conflicts, errors) = layout_files::apply_mod_layers(
        &mut gui2,
        "test_screen",
        &[
            ("mod-a", &mod_a),
            ("mod-b", &mod_b),
            ("mod-bad", &mod_bad),
            ("mod-c", &mod_c),
        ],
        &tokens,
        &mut no_parts,
    );
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].mod_id, "mod-bad");
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].layout, "test_screen");
    assert_eq!(conflicts[0].tag, "BTN_BACK");
    assert_eq!(conflicts[0].field, "left");
    assert_eq!(conflicts[0].earlier_mod, "mod-a");
    assert_eq!(conflicts[0].winner_mod, "mod-c");
    assert_eq!(gui2.controls[0].extent.left, 88);
    assert_eq!(gui2.controls[0].extent.width, 200);

    // 3. Delete-then-edit does not crash and isolates cleanly into LayoutError.
    let mod_del = tmp.path().join("mod_del/ui/test_screen.toml");
    write(
        &mod_del,
        r#"
override = "test_screen"
[[control]]
tag = "BTN_BACK"
remove = true
"#,
    );
    let mut gui3 = stock_gui();
    let (_conflicts, errors) = layout_files::apply_mod_layers(
        &mut gui3,
        "test_screen",
        &[("mod-del", &mod_del), ("mod-a", &mod_a)],
        &tokens,
        &mut no_parts,
    );
    assert_eq!(
        errors.len(),
        1,
        "editing a deleted control must isolate cleanly"
    );
    assert_eq!(errors[0].mod_id, "mod-a");
    assert!(
        gui3.controls.is_empty(),
        "earlier delete layer remains intact"
    );
}

fn make_synthetic_install(root: &Path, talk_line: &[u8]) {
    let mut key = vec![0u8; 64];
    key[..8].copy_from_slice(b"KEY V1  ");
    key[16..20].copy_from_slice(&64u32.to_le_bytes());
    key[20..24].copy_from_slice(&64u32.to_le_bytes());
    fs::create_dir_all(root).unwrap();
    fs::write(root.join("chitin.key"), &key).unwrap();
    let tlk = fmt_odyssey::tlk::Tlk {
        language: 0,
        entries: vec![fmt_odyssey::tlk::TlkEntry {
            flags: fmt_odyssey::tlk::TEXT_PRESENT,
            sound: String::new(),
            volume_variance: 0,
            pitch_variance: 0,
            sound_length: 0,
            text: talk_line.to_vec(),
        }],
        lent: BTreeMap::new(),
    };
    fs::write(root.join("dialog.tlk"), tlk.write().unwrap()).unwrap();
}

#[test]
fn k1_skin_resolver_mounts_only_ui_files_art_and_fonts() {
    approved_tests::init_stage_plugins();
    use fmt_odyssey::ResType;
    use vfs::profile::{LayerKind, Profile, ProfileLayer, ProfileMount};
    use vfs::resolver::{Resolver, TextureQuality};
    use vfs::{DirIndex, Game};

    let tmp = TempDir::new("k1_skin_ui_only");
    let k1_root = tmp.path().join("k1");
    let k2_root = tmp.path().join("k2");
    let mod_root = tmp.path().join("k1_mod");
    make_synthetic_install(&k1_root, b"K1 Stock Text");
    make_synthetic_install(&k2_root, b"K2 Skin Stock Text");

    let mod_tlk = fmt_odyssey::tlk::Tlk {
        language: 0,
        entries: vec![fmt_odyssey::tlk::TlkEntry {
            flags: fmt_odyssey::tlk::TEXT_PRESENT,
            sound: String::new(),
            volume_variance: 0,
            pitch_variance: 0,
            sound_length: 0,
            text: b"K1 Mod Replacement Text".to_vec(),
        }],
        lent: BTreeMap::new(),
    };
    fs::create_dir_all(mod_root.join("override")).unwrap();
    fs::write(mod_root.join("dialog.tlk"), mod_tlk.write().unwrap()).unwrap();
    write(
        &mod_root.join("ui/tokens.json"),
        r##"{ "color": { "k1": { "base": { "$value": "#ff2244" } } } }"##,
    );
    write(&mod_root.join("override/mod_art.tga"), "tga");
    write(&mod_root.join("override/mod_font.txi"), "fontheight 0.1\n");
    write(&mod_root.join("override/mod_screen.gui"), "gui");
    write(&mod_root.join("override/mod_table.2da"), "2da");
    write(&mod_root.join("override/mod_npc.utc"), "utc");
    write(&mod_root.join("override/mod_script.ncs"), "ncs");

    let profile = Profile {
        schema_version: 1,
        name: "k1-skin-test".into(),
        game: Game::Kotor1,
        layers: vec![ProfileLayer {
            kind: LayerKind::ModFolder,
            enabled: true,
            path: Some("k1_mod".into()),
            name: "k1-mod".into(),
            namespace: None,
            hidden_files: Vec::new(),
        }],
        rules_override: None,
        foundation: Default::default(),
        manager: Default::default(),
    };
    let k1_index = Arc::new(DirIndex::build(&k1_root).unwrap());
    let k2_index = Arc::new(DirIndex::build(&k2_root).unwrap());
    let mount = ProfileMount::stage(profile, Some(tmp.path()), &k1_root, None).unwrap();
    let k1_res =
        Resolver::base_with_profile(Game::Kotor1, &k1_index, TextureQuality::High, &mount).unwrap();
    let k2_base = Resolver::base(Game::Kotor2, &k2_index, TextureQuality::High).unwrap();
    let k2_skin = k2_base.with_ui_overlays(&k1_res.overlay_dirs);

    // K1 mod's UI files, art, and fonts are mounted on the skin resolver.
    assert!(k2_skin.find("mod_art", ResType::TGA).is_some());
    assert!(k2_skin.find("mod_font", ResType::TXI).is_some());
    assert!(k2_skin.find("mod_screen", ResType::GUI).is_some());
    assert!(
        k2_skin
            .overlay_dirs
            .iter()
            .any(|(_, idx)| idx.get("ui/tokens.json").is_some())
    );
    // K1 mod's non-UI files are NOT mounted on the skin resolver.
    assert!(k2_skin.find("mod_table", ResType::TWO_DA).is_none());
    assert!(k2_skin.find("mod_npc", ResType::UTC).is_none());
    assert!(k2_skin.find("mod_script", ResType::NCS).is_none());

    // Campaign sees the K1 mod's dialog.tlk, while borrowed KOTOR 2 skin keeps KOTOR 2's text.
    let assets = ui::assets::GuiAssets::with(Game::Kotor1, k1_index, k1_res)
        .with_skin(Game::Kotor2, k2_skin);
    assert_eq!(
        assets.text(Source::Campaign, 0).as_deref(),
        Some(b"K1 Mod Replacement Text".as_slice())
    );
    assert_eq!(
        assets.text(Source::Skin, 0).as_deref(),
        Some(b"K2 Skin Stock Text".as_slice())
    );
}

#[test]
fn t8_k1_campaign_with_mod_dialog_tlk_keeps_k2_skin_text() {
    approved_tests::init_stage_plugins();
    use fmt_odyssey::tlk::{TEXT_PRESENT, Tlk, TlkEntry};
    use vfs::profile::{LayerKind, Profile, ProfileLayer, ProfileMount};
    use vfs::resolver::{Resolver, TextureQuality};
    use vfs::{DirIndex, Game};

    let discovery = approved_tests::discovery();
    let (Some(k1_inst), Some(k2_inst)) = (discovery.get(Game::Kotor1), discovery.get(Game::Kotor2))
    else {
        println!("T-8: K1 and K2 installs not both present, skipped");
        return;
    };

    let k1_index = Arc::new(DirIndex::of_install(k1_inst).unwrap());
    let k2_index = Arc::new(DirIndex::of_install(k2_inst).unwrap());
    let k2_base = Resolver::base(Game::Kotor2, &k2_index, TextureQuality::High).unwrap();
    let stock_k2_assets =
        ui::assets::GuiAssets::with(Game::Kotor2, Arc::clone(&k2_index), k2_base.clone());
    let options_gui = stock_k2_assets
        .layout(&ui::skin::moved("optionsmain"))
        .expect("stock KOTOR 2 optionsmain layout");
    let (sample_strref, k2_stock_text) = options_gui
        .walk()
        .filter_map(|ctrl| ctrl.text.as_ref().and_then(|t| t.strref))
        .find_map(|strref| {
            let text = stock_k2_assets.text(Source::Campaign, strref)?;
            (!text.is_empty()).then_some((strref, text))
        })
        .expect("KOTOR 2 optionsmain.gui has at least one strref");

    // Throwaway K1 mod shipping a dialog.tlk that replaces every entry through sample_strref.
    let tmp = TempDir::new("t8_k1_dialog_tlk");
    let mod_dir = tmp.path().join("k1_tlk_mod");
    fs::create_dir_all(&mod_dir).unwrap();
    write(
        &mod_dir.join("mod.toml"),
        r#"
[mod]
id = "k1-tlk-mod"
name = "K1 TLK Mod"
version = "0.1.0"
game = "k1"
engine_api = "0.1"
"#,
    );
    let sentinel = b"K1_MOD_POLLUTED_TALK";
    let entries = (0..=sample_strref)
        .map(|_| TlkEntry {
            flags: TEXT_PRESENT,
            sound: String::new(),
            volume_variance: 0,
            pitch_variance: 0,
            sound_length: 0,
            text: sentinel.to_vec(),
        })
        .collect();
    let mod_tlk = Tlk {
        language: 0,
        entries,
        lent: BTreeMap::new(),
    };
    fs::write(mod_dir.join("dialog.tlk"), mod_tlk.write().unwrap()).unwrap();

    let profile = Profile {
        schema_version: 1,
        name: "t8-k1-profile".into(),
        game: Game::Kotor1,
        layers: vec![ProfileLayer {
            kind: LayerKind::ModFolder,
            enabled: true,
            path: Some("k1_tlk_mod".into()),
            name: "k1-tlk-mod".into(),
            namespace: None,
            hidden_files: Vec::new(),
        }],
        rules_override: None,
        foundation: Default::default(),
        manager: Default::default(),
    };
    let mount =
        ProfileMount::stage(profile.clone(), Some(tmp.path()), &k1_inst.data_root, None).unwrap();
    let k1_mod_res =
        Resolver::base_with_profile(Game::Kotor1, &k1_index, TextureQuality::High, &mount).unwrap();
    let k2_skin = k2_base.with_ui_overlays(&k1_mod_res.overlay_dirs);
    let assets = ui::assets::GuiAssets::with(Game::Kotor1, Arc::clone(&k1_index), k1_mod_res)
        .with_skin(Game::Kotor2, k2_skin);

    assert_eq!(
        assets.text(Source::Campaign, sample_strref).as_deref(),
        Some(sentinel.as_slice()),
        "K1 campaign must read the K1 mod's dialog.tlk"
    );
    assert_eq!(
        assets.text(Source::Skin, sample_strref).as_deref(),
        Some(k2_stock_text.as_slice()),
        "borrowed KOTOR 2 skin must keep KOTOR 2's stock talk-table text"
    );

    #[cfg(feature = "rig")]
    {
        let loaded = kjk_game::profile::LoadedProfile::from_profile(profile, Some(tmp.path()))
            .expect("load T-8 K1 profile");
        let k1_assets = ui::assets::GuiAssets::with(
            Game::Kotor1,
            Arc::clone(&k1_index),
            Resolver::base_with_profile(Game::Kotor1, &k1_index, TextureQuality::High, &mount)
                .unwrap(),
        );
        let skinned = kjk_game::screens::skinned_with_profile(k1_assets, &discovery, Some(&loaded))
            .expect("skinned_with_profile");
        assert_eq!(
            skinned.text(Source::Campaign, sample_strref).as_deref(),
            Some(sentinel.as_slice())
        );
        assert_eq!(
            skinned.text(Source::Skin, sample_strref).as_deref(),
            Some(k2_stock_text.as_slice()),
            "game::screens::skinned_with_profile must preserve KOTOR 2 skin text"
        );
    }
    println!(
        "T-8 ok: optionsmain strref {sample_strref} stayed KOTOR 2 text ({:?}) while K1 campaign read mod dialog.tlk",
        String::from_utf8_lossy(&k2_stock_text)
    );
}

struct CaptureWarnings(Arc<std::sync::Mutex<Vec<String>>>);

struct MessageVisitor(String);

impl tracing::field::Visit for MessageVisitor {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            self.0 = format!("{value:?}");
        }
    }
    fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
        if field.name() == "message" {
            self.0 = value.to_string();
        }
    }
}

impl tracing::Subscriber for CaptureWarnings {
    fn enabled(&self, metadata: &tracing::Metadata<'_>) -> bool {
        *metadata.level() <= tracing::Level::WARN
    }
    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
    fn event(&self, event: &tracing::Event<'_>) {
        let mut visitor = MessageVisitor(String::new());
        event.record(&mut visitor);
        if !visitor.0.is_empty() {
            self.0.lock().unwrap().push(visitor.0);
        }
    }
    fn enter(&self, _: &tracing::span::Id) {}
    fn exit(&self, _: &tracing::span::Id) {}
}

#[test]
fn p1_9_synthetic_token_errors_font_fallback_and_standalone_hud_logging() {
    approved_tests::init_stage_plugins();
    use vfs::profile::{LayerKind, Profile, ProfileLayer, ProfileMount};
    use vfs::resolver::{Resolver, TextureQuality};
    use vfs::{DirIndex, Game};

    let tmp = TempDir::new("p1_9_synthetic");
    let game_root = tmp.path().join("tsl");
    make_synthetic_install(&game_root, b"TSL Stock");

    let mod_bad_json = tmp.path().join("mod_bad_json");
    let mod_bad_font = tmp.path().join("mod_bad_font");
    write(&mod_bad_json.join("ui/tokens.json"), "{ not valid json");
    write(
        &mod_bad_font.join("ui/tokens.json"),
        r#"{ "font": { "broken-custom": { "$value": "missing_font_sheet" } } }"#,
    );
    write(&mod_bad_font.join("ui/hud.toml"), "layout = [broken");

    let profile = Profile {
        schema_version: 1,
        name: "p1-9-synthetic".into(),
        game: Game::Kotor2,
        layers: vec![
            ProfileLayer {
                kind: LayerKind::ModFolder,
                enabled: true,
                path: Some("mod_bad_json".into()),
                name: "mod-bad-json".into(),
                namespace: None,
                hidden_files: Vec::new(),
            },
            ProfileLayer {
                kind: LayerKind::ModFolder,
                enabled: true,
                path: Some("mod_bad_font".into()),
                name: "mod-bad-font".into(),
                namespace: None,
                hidden_files: Vec::new(),
            },
        ],
        rules_override: None,
        foundation: Default::default(),
        manager: Default::default(),
    };
    let index = Arc::new(DirIndex::build(&game_root).unwrap());
    let mount = ProfileMount::stage(profile, Some(tmp.path()), &game_root, None).unwrap();
    let res =
        Resolver::base_with_profile(Game::Kotor2, &index, TextureQuality::High, &mount).unwrap();

    let logs = Arc::new(std::sync::Mutex::new(Vec::new()));
    let subscriber = CaptureWarnings(Arc::clone(&logs));
    tracing::subscriber::with_default(subscriber, || {
        let assets = ui::assets::GuiAssets::with(Game::Kotor2, index, res);
        assert_eq!(assets.token_errors().len(), 1);
        assert!(assets.token_errors()[0].contains("mod-bad-json/ui/tokens.json"));
        assert_eq!(assets.token_warnings().len(), 1);
        assert!(assets.token_warnings()[0].contains("mod-bad-font/ui/tokens.json"));
        assert!(assets.token_warnings()[0].contains("missing_font_sheet"));
        assert_eq!(
            assets
                .tokens()
                .fonts
                .get("font.broken-custom")
                .map(String::as_str),
            Some("dialogfont16x16"),
            "missing mod font token must fall back to the default font"
        );

        // Calling mod_standalone_layout twice records and logs the HUD error only once.
        assert!(assets.mod_standalone_layout("hud").is_err());
        assert!(assets.mod_standalone_layout("hud").is_err());
        assert_eq!(assets.layout_errors().len(), 1);
        assert_eq!(assets.layout_errors()[0].mod_id, "mod-bad-font");
        assert_eq!(assets.layout_errors()[0].file, "mod-bad-font/ui/hud.toml");
    });

    let captured = logs.lock().unwrap();
    assert_eq!(
        captured
            .iter()
            .filter(|m| m.contains("mod-bad-json/ui/tokens.json"))
            .count(),
        1,
        "layer_from_vfs error must be logged once: {captured:?}"
    );
    assert_eq!(
        captured
            .iter()
            .filter(|m| m.contains("mod-bad-font/ui/tokens.json"))
            .count(),
        1,
        "missing font fallback warning must be logged once: {captured:?}"
    );
    assert_eq!(
        captured
            .iter()
            .filter(|m| m.contains("mod-bad-font/ui/hud.toml"))
            .count(),
        1,
        "mod standalone layout error must be logged once: {captured:?}"
    );
}

#[test]
fn t9_missing_mod_font_token_falls_back_logs_warning_and_opens_options_and_kjk_screen() {
    approved_tests::init_stage_plugins();
    use vfs::profile::{LayerKind, Profile, ProfileLayer, ProfileMount};
    use vfs::resolver::{Resolver, TextureQuality};
    use vfs::{DirIndex, Game};

    let discovery = approved_tests::discovery();
    let Some(k2_inst) = discovery.get(Game::Kotor2) else {
        println!("T-9: KOTOR 2 install not present, skipped");
        return;
    };

    let tmp = TempDir::new("t9_missing_font");
    let mod_dir = tmp.path().join("bad_font_mod");
    write(
        &mod_dir.join("ui/tokens.json"),
        r#"{
            "font": {
                "body": { "$value": "totally_missing_body_font" },
                "bad-mod": { "accent": { "$value": "totally_missing_custom_font" } }
            }
        }"#,
    );
    write(&mod_dir.join("ui/hud.toml"), "layout = [broken hud");

    let profile = Profile {
        schema_version: 1,
        name: "t9-bad-font".into(),
        game: Game::Kotor2,
        layers: vec![ProfileLayer {
            kind: LayerKind::ModFolder,
            enabled: true,
            path: Some("bad_font_mod".into()),
            name: "bad-font-mod".into(),
            namespace: None,
            hidden_files: Vec::new(),
        }],
        rules_override: None,
        foundation: Default::default(),
        manager: Default::default(),
    };
    let k2_index = Arc::new(DirIndex::of_install(k2_inst).unwrap());
    let mount = ProfileMount::stage(profile, Some(tmp.path()), &k2_inst.data_root, None).unwrap();
    let k2_res =
        Resolver::base_with_profile(Game::Kotor2, &k2_index, TextureQuality::High, &mount).unwrap();

    let logs = Arc::new(std::sync::Mutex::new(Vec::new()));
    let subscriber = CaptureWarnings(Arc::clone(&logs));
    tracing::subscriber::with_default(subscriber, || {
        let mut assets = ui::assets::GuiAssets::with(Game::Kotor2, k2_index, k2_res.clone())
            .with_skin(Game::Kotor2, k2_res);
        assets.set_overrides(true);
        assets.set_replaces_hud(true);

        assert_eq!(
            assets.tokens().fonts.get("font.body").map(String::as_str),
            Some("dialogfont16x16")
        );
        assert_eq!(
            assets
                .tokens()
                .fonts
                .get("font.bad-mod.accent")
                .map(String::as_str),
            Some("dialogfont16x16")
        );
        assert_eq!(assets.token_warnings().len(), 2);

        // Both Options (`optionsmain` override) and a `kjk:` standalone screen still open!
        assert!(
            assets.screen_layout("optionsmain").is_ok(),
            "Options screen must still open with a missing mod font token"
        );
        assert!(
            assets.screen_layout("kjk:layout_test").is_ok(),
            "kjk: standalone screen must still open with a missing mod font token"
        );

        // OverPlay::compose logs the broken replacement HUD error instead of swallowing it.
        let mut over = ui::over_play::OverPlay::default();
        let mut vm = ui::vm::ViewModel::default();
        vm.hud = Some(ui::vm::HudView::default());
        let brush = ui::paint::Brush::new(assets.tokens().tsl, 1.0, false);
        let mut frame = ui::hud_layer::Frame {
            assets: &mut assets,
            vm: &vm,
            brush,
            settings: 0,
            scale_factor: 1.0,
        };
        let composed = over.compose(
            &mut frame,
            (1280.0, 720.0),
            ui::over_play::PlayState::default(),
            Vec::new(),
        );
        assert!(
            composed.hud,
            "must fall back to stock HUD when ui/hud.toml fails"
        );
        assert!(
            assets
                .layout_errors()
                .iter()
                .any(|e| e.mod_id == "bad-font-mod" && e.file == "bad-font-mod/ui/hud.toml")
        );
    });

    let captured = logs.lock().unwrap();
    assert_eq!(
        captured
            .iter()
            .filter(|m| m.contains("totally_missing_body_font"))
            .count(),
        1,
        "missing font.body warning must be logged once: {captured:?}"
    );
    assert_eq!(
        captured
            .iter()
            .filter(|m| m.contains("totally_missing_custom_font"))
            .count(),
        1,
        "missing custom font warning must be logged once: {captured:?}"
    );
    assert!(
        captured
            .iter()
            .any(|m| m.contains("bad-font-mod/ui/hud.toml")),
        "mod HUD layout error must be logged: {captured:?}"
    );
    println!(
        "T-9 ok: Options and kjk:layout_test opened with missing mod font tokens; {} warning(s) logged",
        captured.len()
    );
}

#[test]
fn l2_client_only_profile_reset_and_overlay_path_content_stamps() {
    approved_tests::init_stage_plugins();
    use vfs::profile::{LayerKind, Profile, ProfileLayer, ProfileMount};
    use vfs::resolver::{Resolver, TextureQuality};
    use vfs::{DirIndex, Game};

    let tmp = TempDir::new("l2_overlay_stamps");
    let game_root = tmp.path().join("tsl");
    make_synthetic_install(&game_root, b"TSL Stock");

    let dir_a = tmp.path().join("dir_a");
    let dir_b = tmp.path().join("dir_b");
    write(
        &dir_a.join("ui/tokens.json"),
        r##"{ "color": { "k1": { "base": { "$value": "#ff1122" } } } }"##,
    );
    write(
        &dir_a.join("ui/hud.toml"),
        "layout = \"hud\"\nframe = [800, 600]\n",
    );
    write(
        &dir_b.join("ui/tokens.json"),
        r##"{ "color": { "k1": { "base": { "$value": "#2244ff" } } } }"##,
    );

    let index = Arc::new(DirIndex::build(&game_root).unwrap());
    let stock_res = Resolver::base(Game::Kotor2, &index, TextureQuality::High).unwrap();
    let stage_mod = |rel: &str| {
        let profile = Profile {
            schema_version: 1,
            name: "client-only".into(),
            game: Game::Kotor2,
            layers: vec![ProfileLayer {
                kind: LayerKind::ModFolder,
                enabled: true,
                path: Some(rel.into()),
                // Same overlay name in both profiles to test path/content stamp comparison.
                name: "shared-layer-name".into(),
                namespace: None,
                hidden_files: Vec::new(),
            }],
            rules_override: None,
            foundation: Default::default(),
            manager: Default::default(),
        };
        let mount = ProfileMount::stage(profile, Some(tmp.path()), &game_root, None).unwrap();
        Resolver::base_with_profile(Game::Kotor2, &index, TextureQuality::High, &mount).unwrap()
    };

    let res_a = stage_mod("dir_a");
    let mut assets =
        ui::assets::GuiAssets::with(Game::Kotor2, Arc::clone(&index), stock_res.clone())
            .with_skin(Game::Kotor2, stock_res.clone());
    assert!(!assets.has_active_profile());

    // 1. Mount client-only profile A (`profile_digest = None`).
    assert!(assets.set_profile(
        Game::Kotor2,
        Arc::clone(&index),
        res_a.clone(),
        Some(res_a.clone()),
        None,
    ));
    assets.set_hud_replacers(&["shared-layer-name".into()]);
    assert!(assets.has_active_profile());
    assert!(assets.replaces_hud());
    let color_a = assets.tokens().k1.base;
    assert_ne!(color_a, UiTokens::embedded().k1.base);

    // 2. Identical profile call is a no-op.
    let gen_before = assets.layout_generation();
    assert!(!assets.set_profile(
        Game::Kotor2,
        Arc::clone(&index),
        res_a.clone(),
        Some(res_a.clone()),
        None,
    ));
    assert_eq!(assets.layout_generation(), gen_before);

    // 3. Different path with the SAME overlay name triggers a reload!
    let res_b = stage_mod("dir_b");
    assert!(assets.set_profile(
        Game::Kotor2,
        Arc::clone(&index),
        res_b.clone(),
        Some(res_b.clone()),
        None,
    ));
    let color_b = assets.tokens().k1.base;
    assert_ne!(color_b, color_a);

    // 4. Same path and same byte length edited on disk triggers a reload via content stamp!
    write(
        &dir_b.join("ui/tokens.json"),
        r##"{ "color": { "k1": { "base": { "$value": "#33dd55" } } } }"##,
    );
    let res_b_edited = stage_mod("dir_b");
    assert!(assets.set_profile(
        Game::Kotor2,
        Arc::clone(&index),
        res_b_edited.clone(),
        Some(res_b_edited),
        None,
    ));
    assert_ne!(assets.tokens().k1.base, color_b);

    // 5. Returning from client-only profile (`profile_digest = None`) back to unmodded in SAME campaign resets everything.
    assert!(assets.set_profile(
        Game::Kotor2,
        Arc::clone(&index),
        stock_res.clone(),
        Some(stock_res),
        None,
    ));
    assets.set_hud_replacers(&[]);
    assert!(!assets.has_active_profile());
    assert!(!assets.replaces_hud());
    assert_eq!(assets.tokens().k1.base, UiTokens::embedded().k1.base);
}

#[test]
fn p1_11_campaign_switches_keep_caches_and_set_profile_releases_textures() {
    approved_tests::init_stage_plugins();
    use vfs::resolver::{Resolver, TextureQuality};
    use vfs::{DirIndex, Game};

    let discovery = approved_tests::discovery();
    let (Some(k1_inst), Some(k2_inst)) = (discovery.get(Game::Kotor1), discovery.get(Game::Kotor2))
    else {
        println!("P1-11/T-5: K1 and K2 installs not both present, skipped");
        return;
    };

    let k1_index = Arc::new(DirIndex::of_install(k1_inst).unwrap());
    let k2_index = Arc::new(DirIndex::of_install(k2_inst).unwrap());
    let k1_base = Resolver::base(Game::Kotor1, &k1_index, TextureQuality::High).unwrap();
    let k2_base = Resolver::base(Game::Kotor2, &k2_index, TextureQuality::High).unwrap();

    let count_loaded = |assets: &ui::assets::GuiAssets| -> (usize, usize) {
        let mut count = 0usize;
        let mut bytes = 0usize;
        for id in 1u32..50_000 {
            if let Some(px) = assets.pixels(TextureId(id)) {
                count += 1;
                bytes += px.rgba.len();
            }
        }
        (count, bytes)
    };
    let rss_kb = || -> u64 {
        let pid = std::process::id().to_string();
        std::process::Command::new("ps")
            .args(["-o", "rss=", "-p", &pid])
            .output()
            .ok()
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .and_then(|s| s.trim().parse::<u64>().ok())
            .unwrap_or(0)
    };
    let paint_screens = |assets: &mut ui::assets::GuiAssets| {
        for name in ["mainmenu", "optionsmain", "mipc28x6"] {
            if let Ok((gui, source)) = assets.screen_layout(name) {
                let mut out = DrawList::default();
                let palette = ui::paint::Palette::of_tokens(assets.tokens(), assets.game);
                let mut painter = Painter::new(assets, palette);
                painter.source = source;
                painter.layout(&gui, &|_| ControlState::default(), &mut out);
            }
        }
    };

    // Part A: Unprofiled switches through `GuiAssets::set_campaign` keep caches and never leak.
    let mut unprofiled =
        ui::assets::GuiAssets::with(Game::Kotor1, Arc::clone(&k1_index), k1_base.clone())
            .with_skin(Game::Kotor2, k2_base.clone());
    paint_screens(&mut unprofiled);
    let (uc0, ub0) = count_loaded(&unprofiled);
    let rss_u0 = rss_kb();
    for i in 0..20 {
        if i % 2 == 0 {
            unprofiled.set_campaign(Game::Kotor2, Arc::clone(&k2_index), k2_base.clone());
        } else {
            unprofiled.set_campaign(Game::Kotor1, Arc::clone(&k1_index), k1_base.clone());
        }
        paint_screens(&mut unprofiled);
    }
    let (uc20, ub20) = count_loaded(&unprofiled);
    let rss_u20 = rss_kb();
    println!(
        "AFTER P1-11 set_campaign initial (K1): live_textures={uc0}, pixel_bytes={ub0} ({:.2} MiB), released={}, rss={rss_u0} KiB",
        ub0 as f64 / (1024.0 * 1024.0),
        unprofiled.released(),
    );
    println!(
        "AFTER P1-11 set_campaign after 20 switches: live_textures={uc20}, pixel_bytes={ub20} ({:.2} MiB), released={}, rss={rss_u20} KiB",
        ub20 as f64 / (1024.0 * 1024.0),
        unprofiled.released(),
    );
    assert_eq!(
        unprofiled.released(),
        0,
        "set_campaign without a profile must keep cached textures"
    );
    // Caching both K1 (recoloured) and K2 (unrecoloured) is at most 2x the single-campaign set, never 21x.
    assert!(
        uc20 <= uc0 * 3,
        "set_campaign leaked textures across 20 switches: initial={uc0}, after20={uc20}"
    );

    // Part B: Profile switches through `GuiAssets::set_profile` free old loaded slots and bump `released`.
    let mut profiled =
        ui::assets::GuiAssets::with(Game::Kotor1, Arc::clone(&k1_index), k1_base.clone())
            .with_skin(Game::Kotor2, k2_base.clone());
    paint_screens(&mut profiled);
    let (pc0, pb0) = count_loaded(&profiled);
    let rss_p0 = rss_kb();
    for i in 0..20 {
        let (game, idx, base) = if i % 2 == 0 {
            (Game::Kotor2, Arc::clone(&k2_index), k2_base.clone())
        } else {
            (Game::Kotor1, Arc::clone(&k1_index), k1_base.clone())
        };
        assert!(profiled.set_profile(game, idx, base, Some(k2_base.clone()), None));
        paint_screens(&mut profiled);
    }
    let (pc20, pb20) = count_loaded(&profiled);
    let rss_p20 = rss_kb();
    println!(
        "AFTER P1-11 set_profile initial (K1): live_textures={pc0}, pixel_bytes={pb0} ({:.2} MiB), released=0, rss={rss_p0} KiB",
        pb0 as f64 / (1024.0 * 1024.0),
    );
    println!(
        "AFTER P1-11 set_profile after 20 switches: live_textures={pc20}, pixel_bytes={pb20} ({:.2} MiB), released={}, rss={rss_p20} KiB",
        pb20 as f64 / (1024.0 * 1024.0),
        profiled.released(),
    );
    assert_eq!(
        profiled.released(),
        20,
        "set_profile must bump released every time it clears its caches"
    );
    assert_eq!(
        pc20, pc0,
        "set_profile must free old loaded texture slots instead of accumulating 21x copies"
    );
    assert_eq!(
        pb20, pb0,
        "live CPU pixel bytes after 20 set_profile switches must match 1 campaign, not 21x"
    );
}

#[test]
fn l1_recolour_palette_matches_embedded_stock_tsl_palettes_and_action_bar_uses_active_border() {
    approved_tests::init_stage_plugins();
    let embedded = UiTokens::embedded();
    let mut custom = embedded.as_ref().clone();
    let mut owners = BTreeMap::new();
    let mut diags = Vec::new();
    custom
        .apply_override_json(
            "theme-mod",
            r##"{
                "color": {
                    "k1": {
                        "base": { "$value": "#1188ff" },
                        "hilight": { "$value": "#ffee00" },
                        "disabled": { "$value": "#114477" }
                    },
                    "tsl": {
                        "base": { "$value": "#ff00aa" },
                        "hilight": { "$value": "#ff55cc" },
                        "disabled": { "$value": "#880055" }
                    },
                    "tsl-layout": {
                        "base": { "$value": "#aa00ff" },
                        "hilight": { "$value": "#cc55ff" },
                        "disabled": { "$value": "#550088" }
                    },
                    "tsl-engine": {
                        "base": { "$value": "#ff8800" },
                        "hilight": { "$value": "#ffbb44" },
                        "disabled": { "$value": "#884400" }
                    }
                },
                "border": {
                    "rim": {
                        "$value": "mod_rim_edge",
                        "$extensions": {
                            "com.kjk.nineSlice": {
                                "corner": "mod_rim_corner",
                                "edge": "mod_rim_edge",
                                "width": 12
                            }
                        }
                    }
                },
                "sound": {
                    "quest-new": { "$value": "mod_quest_new", "$extensions": { "com.kjk.sound": { "sound": "mod_quest_new" } } },
                    "quest-complete": { "$value": "mod_quest_done", "$extensions": { "com.kjk.sound": { "sound": "mod_quest_done" } } },
                    "pazaak-draw": { "$value": "mod_pz_draw", "$extensions": { "com.kjk.sound": { "sound": "mod_pz_draw" } } },
                    "pazaak-side": { "$value": "mod_pz_side", "$extensions": { "com.kjk.sound": { "sound": "mod_pz_side" } } },
                    "pazaak-turn": { "$value": "mod_pz_turn", "$extensions": { "com.kjk.sound": { "sound": "mod_pz_turn" } } },
                    "pazaak-set-won": { "$value": "mod_pz_sw", "$extensions": { "com.kjk.sound": { "sound": "mod_pz_sw" } } },
                    "pazaak-set-lost": { "$value": "mod_pz_sl", "$extensions": { "com.kjk.sound": { "sound": "mod_pz_sl" } } },
                    "pazaak-match-won": { "$value": "mod_pz_mw", "$extensions": { "com.kjk.sound": { "sound": "mod_pz_mw" } } },
                    "pazaak-match-lost": { "$value": "mod_pz_ml", "$extensions": { "com.kjk.sound": { "sound": "mod_pz_ml" } } }
                }
            }"##,
            &mut owners,
            &mut diags,
        )
        .expect("override palettes, border, and sounds");

    // L-1: Every stock embedded TSL palette colour still maps to the active custom K1 palette.
    let stock_cases = [
        ("tsl.base", embedded.tsl.base, custom.k1.base),
        ("tsl.hilight", embedded.tsl.hilight, custom.k1.hilight),
        ("tsl.disabled", embedded.tsl.disabled, custom.k1.disabled),
        ("tsl_layout.base", embedded.tsl_layout.base, custom.k1.base),
        (
            "tsl_layout.hilight",
            embedded.tsl_layout.hilight,
            custom.k1.hilight,
        ),
        (
            "tsl_layout.disabled",
            embedded.tsl_layout.disabled,
            custom.k1.disabled,
        ),
        ("tsl_engine.base", embedded.tsl_engine.base, custom.k1.base),
        (
            "tsl_engine.hilight",
            embedded.tsl_engine.hilight,
            custom.k1.hilight,
        ),
        (
            "tsl_engine.disabled",
            embedded.tsl_engine.disabled,
            custom.k1.disabled,
        ),
    ];
    for (name, incoming, expected) in stock_cases {
        assert_eq!(
            ui::skin::recolour_palette_with(&custom, incoming),
            Some(expected),
            "stock TSL colour {name} must map to active custom K1 palette even when TSL tokens are overridden"
        );
    }
    // In KOTOR 2 each colour of a layout becomes the mod's colour of the same
    // palette, and every other colour stays, also a colour near a stock one
    // while no mod is there.
    let tokens = &custom;
    for (stock, custom) in [
        (embedded.tsl, custom.tsl),
        (embedded.tsl_layout, custom.tsl_layout),
        (embedded.tsl_engine, custom.tsl_engine),
    ] {
        for (incoming, expected) in [
            (stock.base, custom.base),
            (stock.hilight, custom.hilight),
            (stock.disabled, custom.disabled),
        ] {
            assert_eq!(ui::skin::mod_colour(tokens, incoming), expected);
            let near = incoming.map(|part| part + 0.004);
            assert_eq!(ui::skin::mod_colour(embedded, near), near);
        }
    }
    let gold = [0.94, 0.66, 0.3];
    assert_eq!(ui::skin::mod_colour(tokens, gold), gold);
    // Overridden TSL colours are NOT treated as stock `.gui` source keys.
    assert_eq!(
        ui::skin::recolour_palette_with(&custom, custom.tsl.base),
        None
    );

    // Action bar setup screen uses the active runtime `border.rim` token.
    let mut vm = ui::vm::ViewModel::default();
    vm.bar_setup = Some(ui::vm::BarSetupView {
        slots: vec![ui::vm::BarSlot::default(); 6],
        powers: vec![(
            ui::intent::BarContent::Power(1),
            ui::vm::WheelEntry {
                name: b"Force Push".to_vec(),
                icon: "ip_push".into(),
                ..ui::vm::WheelEntry::default()
            },
            false,
        )],
        ..ui::vm::BarSetupView::default()
    });
    let screen = ui::screens::open("action_bar", &vm).expect("open action_bar screen");
    let mut gui = Gui {
        tag: "TGuiPanel".into(),
        extent: Rect {
            left: 0,
            top: 0,
            width: 800,
            height: 600,
        },
        border: None,
        color: None,
        alpha: None,
        controls: vec![
            Control {
                id: 1,
                parent: -1,
                kind: Kind::ListBox,
                tag: "LB_ABILITY".into(),
                extent: Rect {
                    left: 40,
                    top: 120,
                    width: 420,
                    height: 360,
                },
                ..Control::default()
            },
            Control {
                id: 2,
                parent: -1,
                kind: Kind::ListBox,
                tag: "LB_DESC".into(),
                extent: Rect {
                    left: 500,
                    top: 120,
                    width: 260,
                    height: 360,
                },
                ..Control::default()
            },
            Control {
                id: 3,
                parent: -1,
                kind: Kind::Button,
                tag: "BTN_SKILLS".into(),
                extent: Rect {
                    left: 40,
                    top: 60,
                    width: 100,
                    height: 30,
                },
                text: Some(Text {
                    font: "dialogfont16x16".into(),
                    ..Text::default()
                }),
                ..Control::default()
            },
        ],
        unread: Vec::new(),
    };
    screen.shape_with_tokens(&mut gui, &custom);
    let pick_border = gui
        .controls
        .iter()
        .filter(|c| c.tag.starts_with("BTN_PICK"))
        .find_map(|c| c.border.as_ref())
        .expect("action_bar must create at least one pick button with rim border");
    assert_eq!(pick_border.corner, "mod_rim_corner");
    assert_eq!(pick_border.edge, "mod_rim_edge");
    assert_eq!(pick_border.dimension, 12);

    // Sound tokens read from active runtime `UiTokens`.
    #[cfg(feature = "rig")]
    {
        assert_eq!(kjk_game::ui_sounds::quest_new(&custom), "mod_quest_new");
        assert_eq!(
            kjk_game::ui_sounds::quest_complete(&custom),
            "mod_quest_done"
        );
        assert_eq!(kjk_game::ui_sounds::pazaak_draw(&custom), "mod_pz_draw");
        assert_eq!(kjk_game::ui_sounds::pazaak_side(&custom), "mod_pz_side");
        assert_eq!(kjk_game::ui_sounds::pazaak_turn(&custom), "mod_pz_turn");
        assert_eq!(kjk_game::ui_sounds::pazaak_set_won(&custom), "mod_pz_sw");
        assert_eq!(kjk_game::ui_sounds::pazaak_set_lost(&custom), "mod_pz_sl");
        assert_eq!(kjk_game::ui_sounds::pazaak_match_won(&custom), "mod_pz_mw");
        assert_eq!(kjk_game::ui_sounds::pazaak_match_lost(&custom), "mod_pz_ml");
        let bank = kjk_game::ui_sounds::resrefs(&custom);
        for expected in [
            "mod_quest_new",
            "mod_quest_done",
            "mod_pz_draw",
            "mod_pz_side",
            "mod_pz_turn",
            "mod_pz_sw",
            "mod_pz_sl",
            "mod_pz_mw",
            "mod_pz_ml",
        ] {
            assert!(
                bank.iter().any(|s| s == expected),
                "ui_sounds::resrefs must include overridden sound {expected}"
            );
        }
    }
}
