//! Phase 3.5 verification suite: end-to-end execution of the client-only sample
//! mod `samples/mods/sith-bleed-hud` against a `sith-bleed` bleed component
//! snapshot, including `UiDataBus` updates, crimson VFX + new-bleed spatial audio
//! cue, bleed expiry, procedural `audio/pulse.wav` decoding, and CPU raster
//! rendering of the patched `mipc28x6` HUD.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use fmt_odyssey::gui::{Gui, Rect};
use mod_abi::view::{ViewEntity, ViewFrameInfo};
use ui::bus::{BusValue, UiDataBus};
use ui::draw::{DrawList, TextureId, Textures};
use ui::layout_files;
use ui::paint::{ControlState, Painter};
use ui::skin::Source;
use ui::tokens::UiTokens;
use wasm_host::{
    CompiledView, Host, ViewAudioTrigger, ViewBusValue, ViewFrameInput, ViewGuest, ViewGuestConfig,
    ViewStepResult, ViewVfxCommand, validate_view,
};

fn sample_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../samples/mods/sith-bleed-hud")
}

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

fn to_bus_value(v: ViewBusValue) -> BusValue {
    match v {
        ViewBusValue::Bool(b) => BusValue::Bool(b),
        ViewBusValue::Int(i) => BusValue::Int(i),
        ViewBusValue::Float(f) => BusValue::Float(f),
        ViewBusValue::Ratio(c, m) => BusValue::Ratio(c, m),
        ViewBusValue::Text(s) => BusValue::Text(s),
        ViewBusValue::Color(c) => BusValue::Color(c),
        ViewBusValue::Icon(icon) => BusValue::Icon(icon),
        ViewBusValue::Vec2 { x, y, visible } => BusValue::Vec2 { x, y, visible },
    }
}

#[test]
fn sith_bleed_hud_wasm_drives_bus_vfx_audio_and_patched_mipc28x6_hud() {
    approved_tests::init_stage_plugins();
    let dir = sample_dir();
    let manifest =
        record::ModManifest::from_file(&dir.join("mod.toml")).expect("parse sith-bleed-hud");
    let section = manifest
        .view_wasm
        .as_ref()
        .expect("[view_wasm] section present");
    let Some(wasm_bytes) = approved_tests::sith_bleed_hud_module(env!("CARGO_TARGET_TMPDIR"))
    else {
        return;
    };

    let host = Host::with_cache(None).expect("create Host");
    let validated = validate_view(&manifest.id, &wasm_bytes).expect("validate sith_bleed_hud.wasm");
    let compiled = CompiledView::compile(&host, &validated).expect("compile sith_bleed_hud.wasm");
    let mut guest = ViewGuest::new(
        compiled,
        ViewGuestConfig {
            mod_id: manifest.id.clone(),
            priority: section.priority,
            load_index: 0,
            components: section.components.clone(),
            targets: section.targets.clone(),
            notices: section.notices.clone(),
            allow_look_steer: manifest.capabilities.view_look_steer,
        },
    )
    .expect("instantiate sith_bleed_hud");

    // Layer tokens.json + ui/mipc28x6.toml onto a stock 800x600 mipc28x6 Gui.
    let mut tokens = UiTokens::embedded().as_ref().clone();
    let mut owners = BTreeMap::new();
    let mut diags = Vec::new();
    let tokens_json = fs::read_to_string(dir.join("ui/tokens.json")).expect("read tokens.json");
    tokens
        .apply_override_json(&manifest.id, &tokens_json, &mut owners, &mut diags)
        .expect("apply sith-bleed-hud tokens.json");
    assert!(diags.is_empty());

    let mut gui = Gui {
        tag: "MIPC28X6".into(),
        extent: Rect {
            left: 0,
            top: 0,
            width: 800,
            height: 600,
        },
        border: None,
        color: None,
        alpha: None,
        controls: Vec::new(),
        unread: Vec::new(),
    };
    let layout_path = dir.join("ui/mipc28x6.toml");
    let layout_tokens = tokens.as_layout_tokens();
    let mut no_parts = |_name: &str| Err::<Gui, String>("no parts".into());
    let (conflicts, errors) = layout_files::apply_mod_layers(
        &mut gui,
        "mipc28x6",
        &[(manifest.id.as_str(), layout_path.as_path())],
        &layout_tokens,
        &mut no_parts,
    );
    assert!(conflicts.is_empty(), "expected no conflicts: {conflicts:?}");
    assert!(errors.is_empty(), "expected no errors: {errors:?}");
    assert!(gui.find("PB_SITH_BLEED").is_some());
    assert!(gui.find("LBL_SITH_BLEED").is_some());

    // Frame 1: target entity 42 begins bleeding (`end_ms = 17_000`, `view_ms = 5_000`, 12.0s left).
    let mut input1 = ViewFrameInput {
        info: ViewFrameInfo {
            view_ms: 5_000,
            dt_secs: 0.016,
            alpha: 1.0,
            own_entity: 1,
            target_entity: 42,
            entity_count: 1,
            flags: 0,
        },
        entities: vec![ViewEntity {
            id: 42,
            pos: [3.0, 4.0, 0.5],
            hp: 4000,
            max_hp: 5000,
            ..Default::default()
        }],
        ..Default::default()
    };
    input1.components.insert(
        "sith-bleed:bleed".into(),
        vec![(42, 17_000u64.to_le_bytes().to_vec())],
    );

    let ViewStepResult::Ok(out1) = guest.step(Arc::new(input1)) else {
        panic!("expected Ok step on frame 1");
    };
    let mut bus = UiDataBus::default();
    for (k, v) in out1.bus_writes {
        assert!(bus.set_mod(&manifest.id, &k, to_bus_value(v)));
    }
    assert_eq!(
        bus.get("mod:sith-bleed-hud:active"),
        Some(&BusValue::Bool(true))
    );
    assert_eq!(
        bus.get("mod:sith-bleed-hud:label"),
        Some(&BusValue::Text("BLEED 12.0s".into()))
    );
    assert!(
        out1.vfx
            .iter()
            .any(|v| matches!(v, ViewVfxCommand::LightPulse { .. })),
        "expected crimson LightPulse on bleeding entity"
    );
    assert!(
        out1.vfx
            .iter()
            .any(|v| matches!(v, ViewVfxCommand::Burst { .. })),
        "expected crimson Burst on bleeding entity"
    );
    assert!(
        out1.audio_triggers.iter().any(
            |a| matches!(a, ViewAudioTrigger::Audio3d { path, .. } if path == "audio/pulse.wav")
        ),
        "expected new-bleed spatial audio cue on first bleeding frame"
    );

    // Frame 2: halfway through bleed (`view_ms = 11_000`, 6.0s left -> 50% progress bar, no repeat audio cue).
    let mut input2 = ViewFrameInput {
        info: ViewFrameInfo {
            view_ms: 11_000,
            dt_secs: 0.016,
            alpha: 1.0,
            own_entity: 1,
            target_entity: 42,
            entity_count: 1,
            flags: 0,
        },
        entities: vec![ViewEntity {
            id: 42,
            pos: [3.0, 4.0, 0.5],
            hp: 2000,
            max_hp: 5000,
            ..Default::default()
        }],
        ..Default::default()
    };
    input2.components.insert(
        "sith-bleed:bleed".into(),
        vec![(42, 17_000u64.to_le_bytes().to_vec())],
    );
    let ViewStepResult::Ok(out2) = guest.step(Arc::new(input2)) else {
        panic!("expected Ok step on frame 2");
    };
    assert!(
        out2.audio_triggers.is_empty(),
        "already-bleeding entity must not retrigger new-bleed audio cue"
    );
    for (k, v) in out2.bus_writes {
        assert!(bus.set_mod(&manifest.id, &k, to_bus_value(v)));
    }
    assert_eq!(
        bus.get("mod:sith-bleed-hud:label"),
        Some(&BusValue::Text("BLEED 6.0s".into()))
    );

    // Paint the patched mipc28x6 progress bar and verify 50% width (100 px of 200 px) in crimson!
    let pb = gui.find("PB_SITH_BLEED").unwrap();
    let mut st_half = ControlState::default();
    bus.apply_bindings(pb, &mut st_half);
    assert!(!st_half.hidden);
    let mut tex = FakeTextures {
        tokens: Arc::new(tokens),
    };
    let palette = tex.tokens.tsl;
    let mut half_list = DrawList::default();
    Painter::new(&mut tex, palette).control(pb, &st_half, &mut half_list);
    assert_eq!(half_list.quads.len(), 1);
    assert!((half_list.quads[0].rect[2] - 100.0).abs() < 0.5);
    assert!(half_list.quads[0].color[0] > 0.7 && half_list.quads[0].color[1] < 0.15);

    // Frame 3: bleed expired (`view_ms = 17_500`) -> HUD bar hides cleanly and removes stale keys.
    let input3 = ViewFrameInput {
        info: ViewFrameInfo {
            view_ms: 17_500,
            dt_secs: 0.016,
            alpha: 1.0,
            own_entity: 1,
            target_entity: 42,
            entity_count: 1,
            flags: 0,
        },
        ..Default::default()
    };
    let ViewStepResult::Ok(out3) = guest.step(Arc::new(input3)) else {
        panic!("expected Ok step on frame 3");
    };
    for k in out3.bus_removals {
        bus.remove_mod(&manifest.id, &k);
    }
    for (k, v) in out3.bus_writes {
        assert!(bus.set_mod(&manifest.id, &k, to_bus_value(v)));
    }
    assert!(bus.get("mod:sith-bleed-hud:label").is_none());
    assert!(bus.get("mod:sith-bleed-hud:color").is_none());
    let mut st_gone = ControlState::default();
    bus.apply_bindings(pb, &mut st_gone);
    assert!(st_gone.hidden, "expired bleed must hide PB_SITH_BLEED");

    // Frame 4: 80 bleeding rows (exceeding the guest's 1 KiB batch buffer, which fits 64 rows)
    // with the player's target at row 75 -> pagination reaches row 75!
    let mut input4 = ViewFrameInput {
        info: ViewFrameInfo {
            view_ms: 20_000,
            dt_secs: 0.016,
            alpha: 1.0,
            own_entity: 1,
            target_entity: 1075,
            entity_count: 1,
            flags: 0,
        },
        entities: vec![ViewEntity {
            id: 1075,
            pos: [1.0, 2.0, 0.61],
            hp: 1000,
            max_hp: 5000,
            ..Default::default()
        }],
        ..Default::default()
    };
    let mut rows = Vec::new();
    for i in 0..80u32 {
        let eid = 1000 + i;
        let end_ms = if eid == 1075 { 24_500u64 } else { 29_000u64 };
        rows.push((eid, end_ms.to_le_bytes().to_vec()));
    }
    input4.components.insert("sith-bleed:bleed".into(), rows);
    let ViewStepResult::Ok(out4) = guest.step(Arc::new(input4)) else {
        panic!("expected Ok step on frame 4");
    };
    for (k, v) in out4.bus_writes {
        assert!(bus.set_mod(&manifest.id, &k, to_bus_value(v)));
    }
    assert_eq!(
        bus.get("mod:sith-bleed-hud:label"),
        Some(&BusValue::Text("BLEED 4.5s".into())),
        "paginated component batch read must reach target entity past row 64"
    );
}
