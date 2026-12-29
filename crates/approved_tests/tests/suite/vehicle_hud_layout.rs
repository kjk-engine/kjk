//! The layout of a mod in the place of the lines about the vehicle
//! (`replaces = ["ui.vehicle_hud"]`, `ui/vehicle_hud.toml`), and the values of the parts of
//! the vehicle that it reads.

use std::path::Path;
use std::sync::Arc;

use ui::assets::{GuiAssets, Surface};
use ui::bus::{BusValue, UiDataBus, VehiclePart, VehicleValues};
use ui::hud_layer::Frame;
use ui::over_play::{OverPlay, PlayState};
use ui::vm::{HudView, ViewModel};
use vfs::profile::{LayerKind, Profile, ProfileLayer, ProfileMount};
use vfs::resolver::{Resolver, TextureQuality};
use vfs::{DirIndex, Game};

const LAYOUT: &str = r#"
layout = "vehicle_hud"
frame = [800, 600]

[[control]]
tag = "LBL_NAME"
kind = "label"
left = 20
top = 500
width = 200
height = 20
bind_text = "core.vehicle.name"

[[repeat]]
count = 4
step = [0, 20]

[[repeat.control]]
tag = "LBL_PART#"
kind = "label"
left = 600
top = 400
width = 180
height = 18
bind_text = "core.vehicle.part.#.name"
bind_visible = "core.vehicle.part.#.visible"
"#;

/// A ship with these parts.
fn values(parts: &[VehiclePart]) -> VehicleValues<'_> {
    VehicleValues {
        name: "Courier",
        seat: "pilot",
        steering: true,
        speed_m_s: 40.0,
        top_speed_m_s: 80.0,
        throttle: 0.5,
        boost: false,
        brake: false,
        assist: true,
        hull: Some((300, 400)),
        shields: [None; 4],
        shield_points: 0,
        stamina: None,
        lock: None,
        target: None,
        target_m: None,
        target_part: None,
        jammed: false,
        missiles: 0,
        missile_m: None,
        power: None,
        heat: None,
        special_ready: None,
        countermeasures_ready: None,
        parts,
    }
}

fn part(name: &str, works: bool, hull: f32) -> VehiclePart {
    VehiclePart {
        name: name.into(),
        works,
        on: true,
        hull,
        heat: 0.25,
    }
}

/// The assets of an install without files, with the mod `hud` in `folder`.
fn assets(folder: &Path, layout: &str) -> GuiAssets {
    let game_root = folder.join("tsl");
    let own = folder.join("hud/ui");
    std::fs::create_dir_all(&game_root).unwrap();
    std::fs::create_dir_all(&own).unwrap();
    let mut key = vec![0u8; 64];
    key[..8].copy_from_slice(b"KEY V1  ");
    key[16..20].copy_from_slice(&64u32.to_le_bytes());
    key[20..24].copy_from_slice(&64u32.to_le_bytes());
    std::fs::write(game_root.join("chitin.key"), &key).unwrap();
    std::fs::write(
        own.join("hud.toml"),
        "layout = \"hud\"\nframe = [800, 600]\n",
    )
    .unwrap();
    std::fs::write(own.join("vehicle_hud.toml"), layout).unwrap();
    let profile = Profile {
        schema_version: 1,
        name: "vehicle-hud".into(),
        game: Game::Kotor2,
        layers: vec![ProfileLayer {
            kind: LayerKind::ModFolder,
            enabled: true,
            path: Some("hud".into()),
            name: "hud".into(),
            namespace: None,
            hidden_files: Vec::new(),
        }],
        rules_override: None,
        foundation: Default::default(),
        manager: Default::default(),
    };
    let index = Arc::new(DirIndex::build(&game_root).unwrap());
    let mount = ProfileMount::stage(profile, Some(folder), &game_root, None).unwrap();
    let base =
        Resolver::base_with_profile(Game::Kotor2, &index, TextureQuality::High, &mount).unwrap();
    let mut assets =
        GuiAssets::with(Game::Kotor2, index, base.clone()).with_skin(Game::Kotor2, base);
    assets.set_hud_replacers(&["hud".into()]);
    assets.set_surface_replacers(Surface::VehicleHud, &["hud".into()]);
    assets
}

/// The tags of the vehicle's layout that one frame draws.
fn drawn(over: &mut OverPlay, assets: &mut GuiAssets, vm: &ViewModel) -> Vec<String> {
    let brush = ui::paint::Brush::new(assets.tokens().tsl, 1.0, true);
    let mut frame = Frame {
        assets,
        vm,
        brush,
        scale_factor: 1.0,
        settings: 0,
    };
    let window = (800.0, 600.0);
    let composed = over.compose(&mut frame, window, PlayState::default(), Vec::new());
    (composed.layers.iter())
        .filter(|layer| layer.layout == "vehicle_hud")
        .flat_map(|layer| layer.list.marks.iter().map(|mark| mark.tag.clone()))
        .filter(|tag| tag.starts_with("LBL_"))
        .collect()
}

#[test]
fn a_mod_replaces_the_vehicle_hud() {
    approved_tests::init_stage_plugins();
    let folder = std::env::temp_dir().join(format!("kjk-vehicle-hud-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let mut vm = ViewModel {
        hud: Some(HudView::default()),
        ..ViewModel::default()
    };
    let parts = [part("Engine", true, 1.0), part("Laser", false, 0.0)];

    let mut good = assets(&folder.join("good"), LAYOUT);
    let mut over = OverPlay::default();
    vm.bus.populate_vehicle(None);
    assert!(drawn(&mut over, &mut good, &vm).is_empty(), "on foot");
    vm.bus.populate_vehicle(Some(&values(&parts)));
    assert_eq!(
        drawn(&mut over, &mut good, &vm),
        ["LBL_NAME", "LBL_PART0", "LBL_PART1"]
    );
    assert!(over.replaces_vehicle_hud(&good));

    // The game shows its own lines when the layout cannot be read.
    let mut broken = assets(
        &folder.join("broken"),
        "layout = \"vehicle_hud\"\nframe = 3\n",
    );
    let mut over = OverPlay::default();
    assert!(drawn(&mut over, &mut broken, &vm).is_empty());
    assert!(!over.replaces_vehicle_hud(&broken));
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn the_values_of_parts_go_with_the_parts() {
    let mut bus = UiDataBus::default();
    let parts = [part("Engine", true, 1.0), part("Laser", false, 0.5)];
    bus.populate_vehicle(Some(&values(&parts)));
    let text = |words: &str| Some(BusValue::Text(words.into()));
    assert_eq!(bus.get("core.vehicle.part_count"), Some(&BusValue::Int(2)));
    assert_eq!(bus.get("core.vehicle.part.1.name").cloned(), text("Laser"));
    assert_eq!(
        bus.get("core.vehicle.part.1.works"),
        Some(&BusValue::Bool(false))
    );
    assert_eq!(
        bus.get("core.vehicle.part.1.hull"),
        Some(&BusValue::Ratio(0.5, 1.0))
    );
    bus.populate_vehicle(Some(&values(&parts[..1])));
    assert_eq!(bus.get("core.vehicle.part.0.name").cloned(), text("Engine"));
    assert_eq!(bus.get("core.vehicle.part.1.name"), None);
    bus.populate_vehicle(None);
    assert_eq!(bus.get("core.vehicle.part.0.name"), None);
    assert_eq!(bus.get("core.vehicle.part_count"), None);
}
