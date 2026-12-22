//! Metal and cloth (`game::surface_metal`): a `[[metal]]` entry reads with
//! its paths under the file's folder, a wrong entry is refused, a mod with
//! metals alone leaves the rock of the mod before it, the entries of every
//! mod are drawn together with pictures of different sizes, and the textures
//! that only a mod's added mesh names are found.
//!
//! Proposed 2026-12-22, awaiting approval. Built only with `--features
//! rig`, as it reads the game's library.

use std::path::{Path, PathBuf};

use asset_odyssey::model::{IDENTITY, MeshIr, ModelIr, NodeIr};
use kjk_game::area_data::AreaData;
use kjk_game::level_data::LevelData;
use kjk_game::model_glb::{GlbMesh, write_glb};
use kjk_game::replacement::added_textures;
use kjk_game::surface_metal::AreaMetals;
use kjk_game::surface_walls::Materials;
use record::ModSource;
use serde_json::json;

const HULL: &str = r#"
[[metal]]
name = "hull"
textures = ["Crawl_Hull"]
bounce = [0.1, 0.2, 0.3]
[metal.paint]
picture = "paint.png"
pbr = "paint_pbr.png"
tile_m = 2.0
[metal.rust]
picture = "rust.png"
pbr = "rust_pbr.png"
tile_m = 0.5
own_colour = 0.25
"#;

const ROCK: &str = r#"
[[rock]]
name = "sandstone"
textures = ["lta_rok02"]
picture = "rock.png"
pbr = "rock_pbr.png"
tile_m = 1.0
"#;

/// A scratch folder of mods, removed when dropped.
struct Mods(PathBuf);

impl Mods {
    fn new(name: &str) -> Mods {
        let dir = std::env::temp_dir().join(format!("kjk-metal-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Mods(dir)
    }

    fn put(&self, rel: &str, bytes: &[u8]) {
        let path = self.0.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    fn picture(&self, rel: &str, size: u32, colour: [u8; 4]) {
        let path = self.0.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        image::RgbaImage::from_pixel(size, size, image::Rgba(colour)).save(path).unwrap();
    }

    // LevelData has private fields, so it cannot be built with `..Default::default()`.
    #[allow(clippy::field_reassign_with_default)]
    fn area_data(&self, mods: &[&str]) -> AreaData {
        let mut level_data = LevelData::default();
        level_data.mods = mods.iter().map(|name| ModSource::Dir(self.0.join(name))).collect();
        AreaData::load(&level_data, "area")
    }
}

impl Drop for Mods {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn reads_a_metal() {
    let m = Materials::parse(HULL, Path::new("/mod/surface/materials.toml")).unwrap();
    let hull = &m.metals[0];
    assert_eq!(hull.textures, ["crawl_hull"]);
    assert_eq!(hull.bounce, Some([0.1, 0.2, 0.3]));
    let [paint, steel, rust] = &hull.close;
    assert_eq!(paint.as_ref().unwrap().picture, Path::new("/mod/surface/paint.png"));
    assert!(paint.as_ref().unwrap().vary);
    assert!(steel.is_none());
    assert_eq!(rust.as_ref().unwrap().own_colour, 0.25);
}

#[test]
fn refuses_a_wrong_metal() {
    let refused = |text: &str| Materials::parse(text, Path::new("m.toml")).is_err();
    assert!(refused(&HULL.replace("[\"Crawl_Hull\"]", "[]")), "no texture");
    assert!(refused(&HULL.replace("tile_m = 2.0", "tile_m = 0.0")), "no size");
    assert!(refused(&HULL.replace("bounce", "fade_m = [9.0, 4.0]\nbounce")), "a fade that ends first");
    assert!(refused(&HULL.replace("bounce", "bounse")), "a word the file does not know");
}

#[test]
fn a_mod_of_metals_alone_leaves_the_rock() {
    let mods = Mods::new("rock");
    mods.put("sand/surface/area.materials.toml", ROCK.as_bytes());
    mods.put("crawler/surface/area.materials.toml", HULL.as_bytes());
    let both = mods.area_data(&["sand", "crawler"]);
    assert_eq!(both.rock().unwrap().unwrap().name, "sandstone");
    assert_eq!(both.metals().unwrap().len(), 1);
    let sand = mods.area_data(&["sand"]);
    assert!(sand.metals().unwrap().is_empty());
    // A later file without metals still takes the rock's place.
    mods.put("bare/surface/area.materials.toml", b"");
    assert!(mods.area_data(&["sand", "bare"]).rock().unwrap().is_none());
}

#[test]
fn draws_the_metals_of_every_mod() {
    let mods = Mods::new("load");
    let second = HULL.replace("Crawl_Hull", "crawl_canvas").replace("\"hull\"", "\"canvas\"");
    for (name, text) in [("a", HULL), ("b", &second)] {
        mods.put(&format!("{name}/surface/area.materials.toml"), text.as_bytes());
        mods.picture(&format!("{name}/surface/paint.png"), 8, [255, 0, 0, 255]);
        mods.picture(&format!("{name}/surface/paint_pbr.png"), 8, [128, 128, 51, 255]);
        mods.picture(&format!("{name}/surface/rust.png"), 4, [0, 255, 0, 255]);
        mods.picture(&format!("{name}/surface/rust_pbr.png"), 4, [128, 128, 255, 255]);
    }
    let metals = AreaMetals::load(mods.area_data(&["a", "b"]).metals().unwrap(), None);
    assert_eq!(metals.metals.len(), 2);
    assert_eq!(metals.slot_of(Some("CRAWL_CANVAS")), Some(1));
    assert_eq!(metals.slot_of(Some("lta_rok02")), None);
    let hull = &metals.metals[0];
    assert_eq!((hull.surfaces.size, hull.surfaces.layers), (8, 2));
    let params = hull.params(true);
    assert_eq!(params.bounce.truncate().to_array(), [0.1, 0.2, 0.3]);
    let [paint, steel, rust] = params.close;
    assert_eq!((paint.look.x, paint.more.w), (0.5, 1.0));
    assert!((paint.mean.x - 1.0).abs() < 1e-3 && paint.mean.y == 0.0);
    assert!((paint.more.z - 0.2).abs() < 1e-3);
    assert_eq!(steel.more.w, 0.0);
    assert_eq!((rust.look.x, rust.more.w), (2.0, 2.0));
    // The same files again keep their pictures.
    let again = AreaMetals::load(mods.area_data(&["a", "b"]).metals().unwrap(), Some(&metals));
    assert!(std::sync::Arc::ptr_eq(&again.metals[0].surfaces, &hull.surfaces));
}

#[test]
fn finds_the_textures_of_added_meshes() {
    let mods = Mods::new("added");
    let added = |material: &str| GlbMesh {
        name: material.into(),
        material: material.into(),
        extras: json!({"kjk_add": true, "template": 0}),
        positions: vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        normals: vec![[0.0, 0.0, 1.0]; 3],
        uv1: vec![[0.0; 2]; 3],
        indices: vec![0, 1, 2],
        ..Default::default()
    };
    let file = write_glb(&[added("Crawl_Hull|"), added("crawl_hull|"), added("floor|")], json!({}));
    mods.put("a/rooms/room.glb", &file);
    let own = MeshIr {
        node: 0,
        positions: vec![[0.0; 3]; 3],
        normals: vec![[0.0, 0.0, 1.0]; 3],
        uv1: vec![[0.0; 2]; 3],
        uv2: Vec::new(),
        indices: vec![0, 1, 2],
        texture: Some("floor".into()),
        lightmap: None,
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
    };
    let node = NodeIr {
        name: "floor".into(),
        parent: None,
        translation: [0.0; 3],
        rotation: [0.0, 0.0, 0.0, 1.0],
        world: IDENTITY,
        animated: false,
    };
    let room = ModelIr {
        name: "room".into(),
        supermodel: None,
        nodes: vec![node],
        meshes: vec![own],
        lights: Vec::new(),
        emitters: Vec::new(),
        animations: Vec::new(),
        animation_scale: 1.0,
        affected_by_fog: false,
        refusals: Vec::new(),
        folded: Vec::new(),
    };
    let found: Vec<_> = added_textures(&mods.area_data(&["a"]), &room, true).into_iter().collect();
    assert_eq!(found, [("crawl_hull".to_string(), 2)]);
    assert!(added_textures(&mods.area_data(&[]), &room, true).is_empty());
}
