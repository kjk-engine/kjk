//! Shared models (`game::shared_model`): a mod holds a model once, as
//! `shared/<name>.glb`, and a room's text file says where it stands. Each
//! placement turns and moves the model's points, normals and lighter
//! versions, and names its own light picture. A room's own file applies
//! without a bake and a part does not, as with a `.glb`. A placement whose
//! shared file is missing or broken leaves the whole room file out. A saved
//! shared file reaches every room that places it.
//!
//! Proposed 2026-12-23, awaiting approval. Built only with `--features
//! rig`, as it reads the game's library.

use std::path::PathBuf;

use asset_odyssey::model::{IDENTITY, MeshIr, ModelIr, NodeIr};
use kjk_game::area_data::{AreaData, System};
use kjk_game::level_data::LevelData;
use kjk_game::model_glb::{GlbMesh, write_glb};
use kjk_game::replacement::{draw_meshes, lighter_meshes, new_lightmaps, unbaked_meshes};
use record::ModSource;
use serde_json::{Value, json};

/// A scratch mod folder, removed when dropped.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let dir = std::env::temp_dir().join(format!("kjk-shared-models-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Folder(dir)
    }

    fn put(&self, rel: &str, bytes: impl AsRef<[u8]>) {
        let path = self.0.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    // LevelData has private fields, so it cannot be built with `..Default::default()`.
    #[allow(clippy::field_reassign_with_default)]
    fn area_data(&self) -> AreaData {
        let mut level_data = LevelData::default();
        level_data.mods = vec![ModSource::Dir(self.0.clone())];
        AreaData::load(&level_data, "area")
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn mesh(texture: &str, lightmap: &str) -> MeshIr {
    MeshIr {
        node: 0,
        positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        normals: vec![[0.0, 0.0, 1.0]; 3],
        uv1: vec![[0.0; 2]; 3],
        uv2: vec![[0.0; 2]; 3],
        indices: vec![0, 1, 2],
        texture: Some(texture.into()),
        lightmap: Some(lightmap.into()),
        transparency_hint: 0,
        skinned: false,
        shadow: false,
        self_illum: [0.0; 3],
        alpha: 1.0,
        ambient: [1.0; 3],
        diffuse: [1.0; 3],
        uv_scroll: None,
        dangly: None,
        referenced: false,
        skin: None,
    }
}

/// A room of a floor (mesh 0) and an old ship (mesh 1).
fn room(name: &str) -> ModelIr {
    ModelIr {
        name: name.into(),
        supermodel: None,
        nodes: vec![NodeIr {
            name: name.into(),
            parent: None,
            translation: [0.0; 3],
            rotation: [0.0, 0.0, 0.0, 1.0],
            world: IDENTITY,
            animated: false,
        }],
        meshes: vec![mesh("floor", "room_lm0"), mesh("old_ship", "room_lm1")],
        lights: Vec::new(),
        emitters: Vec::new(),
        animations: Vec::new(),
        animation_scale: 1.0,
        affected_by_fog: false,
        refusals: Vec::new(),
        folded: Vec::new(),
    }
}

fn part(name: &str, material: &str, extras: Value, corner: [f32; 3]) -> GlbMesh {
    GlbMesh {
        name: name.into(),
        material: material.into(),
        extras,
        positions: vec![corner, [0.0; 3], [0.0, 0.0, 1.0]],
        normals: vec![[1.0, 0.0, 0.0]; 3],
        uv1: vec![[0.5; 2]; 3],
        uv2: vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0]],
        indices: vec![0, 1, 2],
        ..Default::default()
    }
}

/// A ship with a lit hull, its lighter version, and a glass with no light.
fn ship(nose_m: f32) -> Vec<u8> {
    let far = json!({"kjk_lod": {"of": "hull", "error_m": 0.1}});
    write_glb(
        &[
            part("hull", "paint|light", json!({}), [nose_m, 0.0, 0.0]),
            part("far", "paint|light", far, [nose_m, 0.0, 0.5]),
            part("glass", "glass|", json!({}), [0.0, 1.0, 0.0]),
        ],
        json!({}),
    )
}

fn near(a: [f32; 3], b: [f32; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5)
}

const TWO: &str = r#"
hide = [1]
[[place]]
model = "ship"
at = [10.0, 0.0, 2.0]
turn = 90.0
light = "ship_a"
alpha = { glass = 0.6 }
[[place]]
model = "ship"
at = [-5.0, 0.0, 0.0]
light = "ship_b"
light_rect = [0.5, 0.0, 0.25, 0.5]
"#;

#[test]
fn a_room_places_one_model_twice() {
    let ir = room("room_a");
    let folder = Folder::new("twice");
    folder.put("shared/ship.glb", ship(4.0));
    folder.put("rooms/room_a/ships.toml", TWO);
    let area_data = folder.area_data();
    let drawn = draw_meshes(&area_data, &ir, true).expect("the placements fit");
    assert_eq!(drawn.len(), 6, "the room's two meshes, and a hull and a glass for each ship");
    assert!(drawn[1].indices.is_empty(), "the old ship is hidden");
    let (first, second) = (&drawn[2], &drawn[4]);
    assert!(near(first.positions[0], [10.0, 4.0, 2.0]), "a nose along X points along Y after a quarter turn");
    assert!(near(first.normals[0], [0.0, 1.0, 0.0]), "and its normals turn with it");
    assert!(near(second.positions[0], [-1.0, 0.0, 0.0]));
    assert!(near(second.normals[0], [1.0, 0.0, 0.0]));
    assert_eq!((first.lightmap.as_deref(), second.lightmap.as_deref()), (Some("ship_a"), Some("ship_b")));
    assert_eq!(first.uv2[2], [1.0, 1.0]);
    assert_eq!(second.uv2[2], [0.75, 0.5], "the second ship has a rectangle of its picture");
    assert_eq!(drawn[3].lightmap, None, "the glass takes no light picture");
    assert_eq!(drawn[3].texture.as_deref(), Some("glass"));
    assert_eq!((drawn[3].alpha, drawn[5].alpha), (0.6, 1.0), "each ship says how opaque its glass is");
    let lighter = lighter_meshes(&area_data, &ir, true, true).expect("the hull has a lighter version");
    assert_eq!(lighter.iter().map(Vec::len).collect::<Vec<_>>(), [0, 0, 1, 0, 1, 0]);
    assert!(near(lighter[2][0].mesh.positions[0], [10.0, 4.0, 2.5]), "it stands where its full mesh does");
    assert_eq!(lighter[4][0].mesh.lightmap.as_deref(), Some("ship_b"));
    let new: Vec<String> = new_lightmaps(&ir, &drawn).into_iter().map(|new| new.name).collect();
    assert_eq!(new, ["ship_a", "ship_b"], "a bake lights each placement");
}

#[test]
fn placements_follow_the_rules_of_room_files() {
    let ir = room("room_b");
    let place = |light: &str| format!("hide = [1]\n[[place]]\nmodel = \"ship\"\nat = [0, 0, 0]\nlight = \"{light}\"\n");
    let own = Folder::new("own");
    own.put("shared/ship.glb", ship(4.0));
    own.put("rooms/room_b.toml", place("room_lm1"));
    let drawn = unbaked_meshes(&own.area_data(), &ir, true).expect("the room's own file applies without a bake");
    assert_eq!(drawn.len(), 4);
    own.put("rooms/room_b.toml", place("ship_a"));
    assert!(
        unbaked_meshes(&own.area_data(), &ir, true).is_none(),
        "a light picture that only a bake can make keeps the room as KOTOR's without one"
    );
    own.put("rooms/room_b.toml", format!("solid = true\n{}", place("ship_a")));
    let solid = unbaked_meshes(&own.area_data(), &ir, true).expect("a solid file applies everywhere");
    assert_eq!(solid[2].lightmap, None, "with no light picture");
    let part = Folder::new("part");
    part.put("shared/ship.glb", ship(4.0));
    part.put("rooms/room_b/ship.toml", place("room_lm1"));
    assert!(unbaked_meshes(&part.area_data(), &ir, true).is_none(), "a part applies only under a bake");
    assert!(draw_meshes(&part.area_data(), &ir, true).is_some());
}

#[test]
fn a_file_that_cannot_be_placed_leaves_the_room_as_it_is() {
    let ir = room("room_c");
    let folder = Folder::new("missing");
    folder.put("rooms/room_c/ships.toml", TWO);
    assert!(draw_meshes(&folder.area_data(), &ir, true).is_none(), "no shared file, so the old ship is drawn");
    folder.put("shared/ship.glb", b"not a model");
    assert!(draw_meshes(&folder.area_data(), &ir, true).is_none(), "a broken shared file");
    folder.put("shared/ship.glb", ship(4.0));
    assert!(draw_meshes(&folder.area_data(), &ir, true).is_some(), "the file is read once it is there");
    folder.put("rooms/room_c/ships.toml", TWO.replace("turn", "trun"));
    assert!(draw_meshes(&folder.area_data(), &ir, true).is_none(), "an unknown key");
    folder.put("rooms/room_c/ships.toml", TWO.replace("glass =", "door ="));
    assert!(draw_meshes(&folder.area_data(), &ir, true).is_none(), "an opacity for a mesh the model does not have");
    folder.put("rooms/room_c/ships.toml", TWO.replace("0.25, 0.5]", "0.75, 0.5]"));
    assert!(draw_meshes(&folder.area_data(), &ir, true).is_none(), "a rectangle outside the light picture");
}

#[test]
fn a_saved_shared_file_reaches_every_room() {
    let (a, b) = (room("room_d"), room("room_e"));
    let folder = Folder::new("saved");
    folder.put("shared/ship.glb", ship(4.0));
    folder.put("rooms/room_d/ships.toml", TWO);
    folder.put("rooms/room_e/ships.toml", TWO);
    let mut area_data = folder.area_data();
    let nose = |area_data: &AreaData, ir: &ModelIr| draw_meshes(area_data, ir, true).unwrap()[2].positions[0][1];
    assert_eq!((nose(&area_data, &a), nose(&area_data, &b)), (4.0, 4.0));
    assert!(area_data.reload().is_empty());
    folder.put("shared/ship.glb", ship(7.0));
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
    let file = std::fs::File::options().write(true).open(folder.0.join("shared/ship.glb")).unwrap();
    file.set_modified(later).unwrap();
    assert!(area_data.reload().has(System::Replacements));
    assert_eq!((nose(&area_data, &a), nose(&area_data, &b)), (7.0, 7.0));
}
