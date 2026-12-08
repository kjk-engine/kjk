//! Integration tests for Seam E: UI Surface declarations (`ui.dialog`),
//! `dialog.letterbox` token override, 30-reply `core.dialog.*` bus keys,
//! `@dialog:*` built-in actions, and the `radial_wheel` component + sample mod.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use record::{ModManifest, ModSimImpact, classify_mod_sim_impact};
use ui::assets::Surface;
use ui::bus::{BusValue, MAX_DIALOG_REPLIES, UiDataBus, parse_builtin_action};
use ui::draw::{DrawList, TextureId, Textures};
use ui::layout_files;
use ui::paint::{ControlState, Painter};
use ui::skin::Source;
use ui::tokens::UiTokens;
use ui::vm::{DialogView, parse_reply_tag};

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

struct StubTextures {
    tokens: Arc<UiTokens>,
}

impl Textures for StubTextures {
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
fn dialogue_overhaul_surface_and_radial_wheel() {
    let dir = mod_dir("dialogue-wheel");
    let manifest = ModManifest::from_file(&dir.join("mod.toml")).expect("parse manifest");
    assert_eq!(manifest.id, "dialogue-wheel");
    assert_eq!(manifest.replaces, vec!["ui.dialog"]);
    assert_eq!(
        classify_mod_sim_impact(&manifest, &dir, None),
        ModSimImpact::ClientOnly
    );
    assert_eq!(Surface::parse("ui.dialog"), Some(Surface::Dialog));

    // Apply dialogue-wheel's `ui/tokens.json`: verifies `dialog.letterbox == 0.0`.
    let mut tokens = UiTokens::default();
    assert_eq!(tokens.dialog_letterbox, 1.0);
    let mod_tok_text = std::fs::read_to_string(dir.join("ui/tokens.json")).expect("read tokens");
    let mut owners = BTreeMap::new();
    let mut diags = Vec::new();
    tokens
        .apply_override_json("dialogue-wheel", &mod_tok_text, &mut owners, &mut diags)
        .expect("apply dialogue-wheel tokens");
    assert_eq!(tokens.dialog_letterbox, 0.0);

    // Parse `ui/dialog.toml` through kjk's real layout parser.
    let layout_text =
        std::fs::read_to_string(dir.join("ui/dialog.toml")).expect("read dialog.toml");
    let layout_tokens = tokens.as_layout_tokens();
    let parsed = layout_files::parse(
        "dialogue-wheel/ui/dialog.toml",
        &layout_text,
        &layout_tokens,
    )
    .expect("parse dialog.toml");
    let mut no_parts = |_: &str| Err("no parts".to_string());
    let gui = layout_files::standalone_gui(
        "dialogue-wheel/ui/dialog.toml",
        &parsed,
        &layout_tokens,
        &mut no_parts,
    )
    .expect("build standalone dialog gui");
    let wheel_ctrl = gui.find("WHEEL_REPLIES").expect("WHEEL_REPLIES control");
    assert_eq!(
        wheel_ctrl.component.as_deref().map(|c| c.name.as_str()),
        Some("radial_wheel")
    );
    assert_eq!(
        gui.find("BTN_WHEEL_LEAVE")
            .and_then(|c| c.own.on_press.as_deref()),
        Some("@dialog:leave")
    );
    assert_eq!(
        parse_builtin_action("@dialog:reply:29"),
        Some("@dialog:reply:29".into())
    );
    assert_eq!(parse_builtin_action("@dialog:reply:30"), None);

    // Verify `[Tag]` parsing and 30-reply `core.dialog.*` bus population.
    assert_eq!(
        parse_reply_tag("[Persuade] Let us pass peacefully."),
        (Some("Persuade".into()), "Let us pass peacefully.".into())
    );
    assert_eq!(
        parse_reply_tag("[Dark Side] Hand over your credits or die."),
        (
            Some("Dark Side".into()),
            "Hand over your credits or die.".into()
        )
    );

    let replies: Vec<Vec<u8>> = (0..12)
        .map(|i| match i {
            0 => b"1. [Persuade] We come in peace.".to_vec(),
            1 => b"2. [Dark Side] Stand aside or fall.".to_vec(),
            2 => b"3. [Light Side] I will help you.".to_vec(),
            _ => format!("{}. Standard reply {i}.", i + 1).into_bytes(),
        })
        .collect();
    let mut host_only = vec![false; 12];
    host_only[1] = true;
    let dlg = DialogView {
        said: b"State your business on Nar Shaddaa.".to_vec(),
        replies,
        focus: 0,
        scroll: 0,
        marks: Some(vec![(0, b"Atton".to_vec())]),
        host_only,
        leave: Some(true),
        leave_key: b"Esc".to_vec(),
        speaker: Some("Exchange Guard".into()),
        reply_tags: Vec::new(),
        reply_bodies: Vec::new(),
    };
    let mut bus = UiDataBus::default();
    bus.populate_dialog(Some(&dlg));
    assert_eq!(bus.get("core.dialog.active"), Some(&BusValue::Bool(true)));
    assert_eq!(bus.get("core.dialog.reply_count"), Some(&BusValue::Int(12)));
    assert_eq!(
        bus.get("core.dialog.reply.0.tag"),
        Some(&BusValue::Text("Persuade".into()))
    );
    assert_eq!(
        bus.get("core.dialog.reply.0.marks"),
        Some(&BusValue::Text("Atton".into()))
    );
    assert_eq!(
        bus.get("core.dialog.reply.1.host_only"),
        Some(&BusValue::Bool(true))
    );
    assert_eq!(MAX_DIALOG_REPLIES, 30);

    // Paint the replacement `ui/dialog.toml` and verify zero full-width black letterbox bars.
    let mut stub = StubTextures {
        tokens: Arc::new(tokens),
    };
    let palette = stub.tokens.tsl;
    let mut painter = Painter::new(&mut stub, palette);
    painter.bus = Some(&bus);
    let mut list = DrawList::default();
    painter.layout(
        &gui,
        &|control| {
            let mut st = ControlState::default();
            bus.apply_bindings(control, &mut st);
            st
        },
        &mut list,
    );
    assert!(
        !list.quads.is_empty(),
        "radial_wheel must emit wedge and hub quads"
    );
    assert!(
        !list
            .quads
            .iter()
            .any(|q| q.rect[2] >= 799.0 && q.color == [0.0, 0.0, 0.0, 1.0]),
        "replacement dialogue wheel must draw zero full-width black letterbox bars"
    );

    // Polar hit-testing on WHEEL_REPLIES: center hub triggers `@dialog:page_next` (12 replies = 2 pages),
    // upper-right wedge triggers `@dialog:reply:0`, right wedge triggers `@dialog:reply:1`.
    let cx = wheel_ctrl.extent.left as f32 + wheel_ctrl.extent.width as f32 * 0.5;
    let cy = wheel_ctrl.extent.top as f32 + wheel_ctrl.extent.height as f32 * 0.5;
    assert_eq!(
        ui::components::hit_test(wheel_ctrl, &bus, [cx, cy]).as_deref(),
        Some("@dialog:page_next")
    );
    assert_eq!(
        ui::components::hit_test(wheel_ctrl, &bus, [cx + 45.0, cy - 45.0]).as_deref(),
        Some("@dialog:reply:0")
    );
    assert_eq!(
        ui::components::hit_test(wheel_ctrl, &bus, [cx + 55.0, cy]).as_deref(),
        Some("@dialog:reply:1")
    );
}
