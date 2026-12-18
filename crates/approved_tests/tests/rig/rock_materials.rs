//! The rock materials file (`game::surface_walls`): a rock reads with its
//! paths under the file's folder, a rock without textures is refused, and
//! the meshes a rock excepts by their node names are left alone.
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

#[test]
fn leaves_the_excepted_meshes_alone() {
    let text = r#"
[[rock]]
name = "wet"
textures = ["dxn_clif3"]
except_meshes = ["*Tree*", "rock_?"]
picture = "a.png"
pbr = "b.png"
tile_m = 2.5
"#;
    let m = Materials::parse(text, Path::new("m.toml")).unwrap();
    let rock = &m.rocks[0];
    assert_eq!(rock.except, ["*tree*", "rock_?"]);
    let takes = |texture, node| {
        kjk_game::surface_walls::takes(&rock.textures, &rock.except, Some(texture), node)
    };
    assert!(takes("dxn_clif3", "dxn_clif3_c"));
    assert!(!takes("dxn_clif3", "thintree_02"));
    assert!(!takes("DXN_CLIF3", "BigTree_3clf02"));
    assert!(!takes("dxn_grs5", "ground_01"));
    // Only `*` is a pattern: `?` is a letter like any other.
    assert!(takes("dxn_clif3", "rock_a"));
    assert!(!takes("dxn_clif3", "rock_?"));
}

#[test]
fn a_rock_without_exceptions_takes_every_mesh_of_its_textures() {
    let text = "[[rock]]\nname = \"x\"\ntextures = [\"t\"]\npicture = \"a\"\npbr = \"b\"\ntile_m = 2\n";
    let m = Materials::parse(text, Path::new("m.toml")).unwrap();
    assert!(m.rocks[0].except.is_empty());
    assert!(kjk_game::surface_walls::takes(&m.rocks[0].textures, &[], Some("T"), "thintree_02"));
    assert_eq!(
        kjk_game::wall_bake::keyed(&m.rocks[0].textures, &[]),
        m.rocks[0].textures
    );
}
