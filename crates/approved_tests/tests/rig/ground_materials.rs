//! The floor material table (`game::surface_ground`): its entries, a ground
//! file's layer that names one and takes its keys, the layer's own keys
//! winning, and the files a layer that names a material needs.
//!
//! Built only with `--features rig`, as it reads the game's library.

use std::path::{Path, PathBuf};

use kjk_game::ground::Ground;
use kjk_game::surface_ground::GroundMaterials;

const TABLE: &str = r#"
[[ground]]
name = "dune-sand"
textures = ["LTA_FLR01A"]
picture = "sand/dune.png"
pbr = "sand/dune_pbr.png"
tile_m = 2.4
hex = 0.5
hex_turn = 0.03
soft = 0.9
dust = "sand"
sound = "sand"

[[ground]]
name = "packed-crust"
tile_m = 4
"#;

const AREA: &str = r#"
textures = ["lta_flr01a"]
hex_turn = 0.5
[[layers]]
name = "sand"
kind = "surface"
material = "dune-sand"
map = [0.9, 0.8, 0.5]
when = "1"
"#;

fn table() -> GroundMaterials {
    GroundMaterials::parse(TABLE, Path::new("mod/surface/ground.toml")).unwrap()
}

#[test]
fn reads_the_table() {
    let t = table();
    assert_eq!(t.materials.len(), 2);
    let sand = t.get("dune-sand").unwrap();
    assert_eq!(sand.textures, ["lta_flr01a"]);
    assert_eq!(sand.picture, Some(PathBuf::from("mod/surface/sand/dune.png")));
    assert_eq!(sand.dust, Some(collision::Ground::Sand));
    assert_eq!(t.get("packed-crust").unwrap().soft, None);
}

#[test]
fn a_layer_takes_its_material_s_keys() {
    let g = Ground::parse_with(AREA, Path::new("mod/ground/tat_m18aa.toml"), Some(&table())).unwrap();
    let l = &g.layers[0];
    assert_eq!(l.material.as_deref(), Some("dune-sand"));
    // The material's picture stays next to the table, not the area file.
    assert_eq!(l.picture, Some(PathBuf::from("mod/surface/sand/dune.png")));
    assert_eq!(l.tile_m, 2.4);
    assert_eq!(l.hex, Some(0.5));
    assert_eq!(l.hex_turn, 0.03);
    assert_eq!(l.soft, Some(0.9));
    assert_eq!(l.sound, Some(collision::Ground::Sand));
}

#[test]
fn the_layer_s_own_keys_win() {
    let text = AREA.replace(
        "material = \"dune-sand\"",
        "material = \"dune-sand\"\npicture = \"beach.png\"\ntile_m = 1.2\nhex = 0\nsoft = 0.4\nsound = \"water\"",
    );
    let g = Ground::parse_with(&text, Path::new("mod/ground/x.toml"), Some(&table())).unwrap();
    let l = &g.layers[0];
    assert_eq!(l.picture, Some(PathBuf::from("mod/ground/beach.png")));
    assert_eq!(l.tile_m, 1.2);
    // A hex of 0 in the layer turns the material's hex tiling off.
    assert_eq!(l.hex, None);
    assert_eq!(l.soft, Some(0.4));
    assert_eq!(l.sound, Some(collision::Ground::Water));
    assert_eq!(l.dust, Some(collision::Ground::Sand));
}

#[test]
fn a_material_with_few_keys_leaves_the_file_s_defaults() {
    let text = AREA.replace("dune-sand", "packed-crust");
    let g = Ground::parse_with(&text, Path::new("x.toml"), Some(&table())).unwrap();
    let l = &g.layers[0];
    assert_eq!(l.tile_m, 4.0);
    assert_eq!(l.picture, None);
    assert_eq!(l.hex, None);
    // The file's own hex_turn stands where neither gives one.
    assert_eq!(l.hex_turn, 0.5);
    assert_eq!((l.soft, l.dust, l.sound), (None, None, None));
}

#[test]
fn a_layer_without_a_material_reads_as_before() {
    let text = AREA.replace("material = \"dune-sand\"\n", "");
    let g = Ground::parse_with(&text, Path::new("x.toml"), Some(&table())).unwrap();
    let l = &g.layers[0];
    assert_eq!(l.tile_m, 2.0);
    assert_eq!((l.material.as_deref(), l.picture.as_ref(), l.soft), (None, None, None));
    // No table is needed either.
    assert!(Ground::parse(&text, Path::new("x.toml")).is_ok());
}

#[test]
fn refuses_a_missing_table_or_material_and_a_bad_entry() {
    assert!(Ground::parse(AREA, Path::new("x.toml")).is_err());
    let unknown = AREA.replace("dune-sand", "beach-sand");
    assert!(Ground::parse_with(&unknown, Path::new("x.toml"), Some(&table())).is_err());
    let bad_sound = TABLE.replace("sound = \"sand\"", "sound = \"crunchy\"");
    assert!(GroundMaterials::parse(&bad_sound, Path::new("x.toml")).is_err());
    let twice = format!("{TABLE}\n[[ground]]\nname = \"dune-sand\"\n");
    assert!(GroundMaterials::parse(&twice, Path::new("x.toml")).is_err());
    let unknown_key = TABLE.replace("soft = 0.9", "soft = 0.9\nwet = 0.5");
    assert!(GroundMaterials::parse(&unknown_key, Path::new("x.toml")).is_err());
}
