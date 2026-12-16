//! The rock materials file (`game::surface_walls`): a rock reads with its
//! paths under the file's folder, and a rock without textures is refused.
//!
//! Moved 2026-12-15 from the unit tests inside the game, awaiting approval.
//! Built only with `--features rig`, as it reads the game's library.

use std::path::Path;

use kjk_game::surface_walls::Materials;

#[test]
fn reads_a_rock() {
    let text = r#"
[[rock]]
name = "wet"
textures = ["DXN_CLIF3"]
picture = "rock/wet.png"
pbr = "rock/wet_pbr.png"
tile_m = 2.5
"#;
    let m = Materials::parse(text, Path::new("/mod/surface/materials.toml")).unwrap();
    assert_eq!(m.rocks[0].textures, ["dxn_clif3"]);
    assert_eq!(m.rocks[0].picture, Path::new("/mod/surface/rock/wet.png"));
    assert_eq!(m.rocks[0].sharpness, 4.0);
    assert_eq!(m.rocks[0].bank_width_m, kjk_game::wall_shape::SOIL_OUT_M);
    assert_eq!(m.rocks[0].bank_height_m, kjk_game::wall_shape::SOIL_HEIGHT_M);
}

#[test]
fn refuses_a_rock_without_textures() {
    let text = "[[rock]]\nname = \"x\"\ntextures = []\npicture = \"a\"\npbr = \"b\"\ntile_m = 2\n";
    assert!(Materials::parse(text, Path::new("m.toml")).is_err());
}
