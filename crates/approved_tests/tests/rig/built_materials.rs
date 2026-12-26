//! Built surfaces (`game::surface_built`): a `[[built]]` entry and the older
//! `[[metal]]` read alike, with their paths under the file's folder, and each
//! layer has the metal value of its kind unless the file sets one. A wrong
//! entry is refused. A mod with built materials alone leaves the rock of the
//! mod before it. The entries of every mod are drawn together, however many
//! they are, and share their pictures. The textures that only a mod's added
//! mesh names are found.
//!
//! Proposed 2026-12-22, awaiting approval. Built only with `--features
//! rig`, as it reads the game's library.

use std::path::{Path, PathBuf};

use asset_odyssey::model::{IDENTITY, MeshIr, ModelIr, NodeIr};
use bevy::prelude::{Assets, Image};
use bevy::render::storage::ShaderBuffer;
use kjk_game::area_data::AreaData;
use kjk_game::level_data::LevelData;
use kjk_game::model_glb::{GlbMesh, write_glb};
use kjk_game::replacement::added_textures;
use kjk_game::surface_built::{AreaBuilt, BuiltPlaces};
use kjk_game::surface_walls::Materials;
use record::ModSource;
use serde_json::json;

const HULL: &str = r#"
[[built]]
name = "hull"
textures = ["Crawl_Hull"]
bounce = [0.1, 0.2, 0.3]
[built.paint]
picture = "paint.png"
pbr = "paint_pbr.png"
tile_m = 2.0
[built.rust]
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
        let dir = std::env::temp_dir().join(format!("kjk-built-{name}-{}", std::process::id()));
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
        image::RgbaImage::from_pixel(size, size, image::Rgba(colour))
            .save(path)
            .unwrap();
    }

    // LevelData has private fields, so it cannot be built with `..Default::default()`.
    #[allow(clippy::field_reassign_with_default)]
    fn area_data(&self, mods: &[&str]) -> AreaData {
        let mut level_data = LevelData::default();
        level_data.mods = mods
            .iter()
            .map(|name| ModSource::Dir(self.0.join(name)))
            .collect();
        AreaData::load(&level_data, "area")
    }
}

impl Drop for Mods {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn reads_a_built_material() {
    let file = Path::new("/mod/surface/materials.toml");
    let m = Materials::parse(HULL, file).unwrap();
    let hull = &m.built[0];
    assert_eq!(hull.textures, ["crawl_hull"]);
    assert_eq!(hull.bounce, Some([0.1, 0.2, 0.3]));
    let [paint, steel, rust, dust, stain] = &hull.close;
    assert_eq!(
        paint.as_ref().unwrap().picture,
        Path::new("/mod/surface/paint.png")
    );
    assert!(paint.as_ref().unwrap().vary);
    assert!(steel.is_none() && dust.is_none() && stain.is_none());
    assert_eq!(rust.as_ref().unwrap().own_colour, 0.25);
    // The older name reads the same, and a file may hold both.
    let old = HULL.replace("built", "metal");
    assert_eq!(Materials::parse(&old, file).unwrap().built, m.built);
    assert_eq!(
        Materials::parse(&format!("{old}{HULL}"), file)
            .unwrap()
            .built
            .len(),
        2
    );
}

#[test]
fn a_layer_has_the_metal_of_its_kind() {
    let layer = |kind: &str, more: &str| {
        format!("[built.{kind}]\npicture = \"p.png\"\npbr = \"n.png\"\ntile_m = 1.0\n{more}")
    };
    let read = |more: &str| {
        let layers: String = ["paint", "steel", "rust", "dust", "stain"]
            .map(|kind| layer(kind, more))
            .concat();
        let text = format!("[[built]]\nname = \"wall\"\ntextures = [\"wall\"]\n{layers}");
        let read = Materials::parse(&text, Path::new("m.toml")).unwrap();
        read.built[0]
            .close
            .each_ref()
            .map(|close| close.as_ref().unwrap().metal)
    };
    assert_eq!(read(""), [0.0, 1.0, 0.0, 0.0, 0.0]);
    assert_eq!(read("metal = 0.25\n"), [0.25; 5]);
}

#[test]
fn reads_the_light_through_a_skin() {
    let read = |table: &str| {
        let text = format!("[[built]]\nname = \"skin\"\ntextures = [\"skin\"]\n{table}");
        Materials::parse(&text, Path::new("m.toml")).map(|m| m.built[0].clone())
    };
    assert_eq!(read("").unwrap().through, [0.0; 3]);
    let plain = read("[built.through]\ncolour = [1.0, 0.5, 0.2]\n").unwrap();
    assert_eq!(plain.through, [1.0, 0.5, 0.2]);
    assert_eq!(plain.below, [1.0, 1.0, 1.0, 0.0]);
    let tinted =
        "[built.through]\ncolour = [1.0, 0.5, 0.2]\nbelow = [2.0, 1.5, 1.0]\nbelow_pale = 0.5\n";
    assert_eq!(read(tinted).unwrap().below, [2.0, 1.5, 1.0, 0.5]);
    assert!(
        read("[built.through]\ncolour = [5.0, 0.5, 0.2]\n").is_err(),
        "too much light"
    );
    assert!(
        read(&tinted.replace("0.5\n", "1.5\n")).is_err(),
        "paler than grey"
    );
}

#[test]
fn refuses_a_wrong_material() {
    let refused = |text: &str| Materials::parse(text, Path::new("m.toml")).is_err();
    assert!(
        refused(&HULL.replace("[\"Crawl_Hull\"]", "[]")),
        "no texture"
    );
    assert!(
        refused(&HULL.replace("tile_m = 2.0", "tile_m = 0.0")),
        "no size"
    );
    assert!(
        refused(&HULL.replace("bounce", "fade_m = [9.0, 4.0]\nbounce")),
        "a fade that ends first"
    );
    assert!(
        refused(&HULL.replace("bounce", "bounse")),
        "a word the file does not know"
    );
    assert!(
        refused(&HULL.replace("tile_m = 2.0", "tile_m = 2.0\nedge = 0.5")),
        "an edge on the paint, which lies under the rest"
    );
}

#[test]
fn a_mod_of_built_materials_alone_leaves_the_rock() {
    let mods = Mods::new("rock");
    mods.put("sand/surface/area.materials.toml", ROCK.as_bytes());
    mods.put("crawler/surface/area.materials.toml", HULL.as_bytes());
    let both = mods.area_data(&["sand", "crawler"]);
    assert_eq!(both.rock().unwrap().unwrap().name, "sandstone");
    assert_eq!(both.built().unwrap().len(), 1);
    let sand = mods.area_data(&["sand"]);
    assert!(sand.built().unwrap().is_empty());
    // A later file without built materials still takes the rock's place.
    mods.put("bare/surface/area.materials.toml", b"");
    assert!(mods.area_data(&["sand", "bare"]).rock().unwrap().is_none());
}

#[test]
fn draws_the_materials_of_every_mod() {
    let mods = Mods::new("load");
    let second = HULL
        .replace("Crawl_Hull", "crawl_canvas")
        .replace("\"hull\"", "\"canvas\"");
    for (name, text) in [("a", HULL), ("b", &second)] {
        mods.put(
            &format!("{name}/surface/area.materials.toml"),
            text.as_bytes(),
        );
        mods.picture(&format!("{name}/surface/paint.png"), 8, [255, 0, 0, 255]);
        mods.picture(
            &format!("{name}/surface/paint_pbr.png"),
            8,
            [128, 128, 51, 255],
        );
        mods.picture(&format!("{name}/surface/rust.png"), 4, [0, 255, 0, 255]);
        mods.picture(
            &format!("{name}/surface/rust_pbr.png"),
            4,
            [128, 128, 255, 255],
        );
    }
    let built = AreaBuilt::load(mods.area_data(&["a", "b"]).built().unwrap(), None);
    assert_eq!(built.materials.len(), 2);
    assert_eq!(built.material_of(Some("CRAWL_CANVAS")), Some(1));
    assert_eq!(built.material_of(Some("lta_rok02")), None);
    // The small pictures are brought to the size of the large ones.
    let arrays: Vec<_> = built
        .arrays
        .iter()
        .map(|array| (array.size, array.pictures()))
        .collect();
    assert_eq!(arrays, [(8, 4), (8, 4)]);
    let params = built.params(0, true);
    assert_eq!(params.bounce.truncate().to_array(), [0.1, 0.2, 0.3]);
    // Each layer ends with the material's own edge, whether it is there or not.
    assert_eq!(params.close.map(|close| close.mean.w), [0.8; 5]);
    let [paint, steel, rust, ..] = params.close;
    assert_eq!((paint.look.x, paint.place.x, paint.place.y), (0.5, 1, 0));
    assert!((paint.mean.x - 1.0).abs() < 1e-3 && paint.mean.y == 0.0);
    assert!((paint.more.z - 0.2).abs() < 1e-3);
    assert_eq!(steel.place.x, 0);
    assert_eq!((rust.look.x, rust.place.x, rust.place.y), (2.0, 2, 1));
    // A layer's own edge takes the place of the material's.
    let own = HULL.replace("own_colour = 0.25", "edge = 0.25");
    mods.put("c/surface/area.materials.toml", own.as_bytes());
    for name in ["paint", "paint_pbr", "rust", "rust_pbr"] {
        mods.picture(&format!("c/surface/{name}.png"), 4, [9, 9, 9, 255]);
    }
    let own = AreaBuilt::load(mods.area_data(&["c"]).built().unwrap(), None);
    let edges = own.params(0, true).close.map(|close| close.mean.w);
    assert_eq!(edges, [0.8, 0.8, 0.25, 0.8, 0.8]);
    // The same files again keep their pictures.
    let again = AreaBuilt::load(mods.area_data(&["a", "b"]).built().unwrap(), Some(&built));
    assert!(std::sync::Arc::ptr_eq(&again.arrays[0], &built.arrays[0]));
}

#[test]
fn draws_any_number_of_materials_from_shared_pictures() {
    let mods = Mods::new("many");
    let count = 300;
    let text: String = (0..count)
        .map(|i| {
            // Every tenth material has a paint of its own.
            let paint = if i % 10 == 0 {
                format!("own{i}")
            } else {
                "paint".into()
            };
            HULL.replace("Crawl_Hull", &format!("wall{i}"))
                .replace("\"paint.png", &format!("\"{paint}.png"))
        })
        .collect();
    mods.put("a/surface/area.materials.toml", text.as_bytes());
    for i in (0..count).step_by(10) {
        mods.picture(&format!("a/surface/own{i}.png"), 8, [i as u8, 0, 0, 255]);
    }
    for name in ["paint", "paint_pbr", "rust", "rust_pbr"] {
        mods.picture(&format!("a/surface/{name}.png"), 8, [9, 9, 9, 255]);
    }
    let area = mods.area_data(&["a"]);
    let built = AreaBuilt::load(area.built().unwrap(), None);
    assert_eq!(built.materials.len(), count);
    assert_eq!(built.material_of(Some("wall299")), Some(299));
    // 30 paints of their own, one paint and one rust, and two pbr pictures.
    assert_eq!(
        built
            .arrays
            .iter()
            .map(|a| a.pictures())
            .collect::<Vec<_>>(),
        [32, 2]
    );
    // 8, 4, 2 and 1 texels wide, of 4 bytes each.
    assert_eq!(built.bytes(), 34 * (64 + 16 + 4 + 1) * 4);

    // Each material gets a place of its own on the graphics card, and shares
    // the pictures. An area without built materials frees them.
    let (mut images, mut buffers) = (
        Assets::<Image>::default(),
        Assets::<ShaderBuffer>::default(),
    );
    let mut places = BuiltPlaces::default();
    places.renew(Some(&built), false, &mut images, &mut buffers);
    assert_eq!(
        (places.places.len(), images.len(), buffers.len()),
        (count, 2, count)
    );
    let first = places.places[0].clone();
    assert_ne!(first.params, places.places[256].params);
    assert_eq!(first.colour, places.places[256].colour);
    // A picture that changed on disk is a new texture. The other array and
    // the numbers' buffers stay.
    mods.picture("a/surface/own0.png", 8, [1, 200, 3, 128]);
    let fresh = AreaBuilt::load(area.built().unwrap(), Some(&built));
    places.renew(Some(&fresh), false, &mut images, &mut buffers);
    assert_ne!(places.places[0].colour, first.colour);
    assert_eq!(
        (&places.places[0].pbr, &places.places[0].params),
        (&first.pbr, &first.params)
    );
    places.renew(None, false, &mut images, &mut buffers);
    assert!(places.places.is_empty());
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
    let file = write_glb(
        &[added("Crawl_Hull|"), added("crawl_hull|"), added("floor|")],
        json!({}),
    );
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
        id: 0,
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
    let found: Vec<_> = added_textures(&mods.area_data(&["a"]), &room, true)
        .into_iter()
        .collect();
    assert_eq!(found, [("crawl_hull".to_string(), 2)]);
    assert!(added_textures(&mods.area_data(&[]), &room, true).is_empty());
}
