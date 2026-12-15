//! An area's ground file (`game::ground`): its layers and their weights, the
//! most layers a file may have, the mask over a square of walkmesh, and the
//! distance from each cell to the nearest plant.
//!
//! Moved 2026-12-15 from the unit tests inside the game, awaiting approval.
//! Built only with `--features rig`, as it reads the game's library.

use std::path::Path;

use glam::Vec2;
use kjk_game::ground::{Ground, GroundMask, Kind, MARGIN_CELLS, PLANTS_FAR_M, distance_to};

const FILE: &str = r#"
textures = ["DXN_GRS6"]
vars = ["worn = 1 - smooth(0.4, 1.2, track)"]
[[layers]]
name = "track"
kind = "surface"
map = [1, 1, 1]
when = "1.2 * worn"
[[layers]]
name = "leaves"
kind = "cover"
map = [1, 0.5, 0]
when = "0.5"
shade = [0.1, 0.3]
"#;

#[test]
fn reads_a_file_and_weighs_its_layers() {
    let ground = Ground::parse(FILE, Path::new("402dxn.toml")).unwrap();
    assert_eq!(ground.textures, ["dxn_grs6"]);
    assert_eq!(ground.layers.len(), 2);
    assert_eq!(ground.layers[1].kind, Kind::Cover);
    // On the track's middle line (track 0) the track weighs 1.2.
    let w = ground.weights(
        [12.0, 12.0, 12.0, 1.0, 1.0, 0.0, 12.0, 0.0, 16.0],
        Vec2::ZERO,
    );
    assert!(
        (w[0] - 1.2).abs() < 1e-5 && (w[1] - 0.5).abs() < 1e-5,
        "{w:?}"
    );
}

#[test]
fn refuses_too_many_layers() {
    let mut text = String::from("textures = [\"a\"]\n");
    for i in 0..5 {
        text += &format!(
            "[[layers]]\nname = \"l{i}\"\nkind = \"surface\"\nmap = [0, 0, 0]\nwhen = \"1\"\n"
        );
    }
    assert!(Ground::parse(&text, Path::new("x.toml")).is_err());
}

#[test]
fn masks_a_square_of_walkmesh() {
    let ground = Ground::parse(FILE, Path::new("402dxn.toml")).unwrap();
    let faces = vec![
        (1u32, [[0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [4.0, 4.0, 0.0]]),
        (1u32, [[0.0, 0.0, 0.0], [4.0, 4.0, 0.0], [0.0, 4.0, 0.0]]),
    ];
    let mask = GroundMask::build(&ground, &faces, None, &[], &[]).unwrap();
    assert_eq!(mask.cell, 0.5);
    assert_eq!(mask.width, 8 + 2 * MARGIN_CELLS as usize);
    // The cover layer's 0.5 is a quarter of MAX_WEIGHT in every cell.
    let middle = (mask.height / 2 * mask.width + mask.width / 2) * 4;
    assert_eq!(mask.data[middle + 1], 64);
}

#[test]
fn measures_the_distance_to_plants() {
    let d = distance_to(&[Vec2::new(1.25, 1.25)], Vec2::ZERO, 0.5, 20, 10);
    assert_eq!(d[2 * 20 + 2], 0.0);
    assert!((d[2 * 20 + 12] - 5.0).abs() < 0.01);
    assert!((d[9 * 20 + 9] - 7.0f32.hypot(7.0) * 0.5).abs() < 0.4);
    let none = distance_to(&[], Vec2::ZERO, 0.5, 4, 4);
    assert!(none.iter().all(|v| *v == PLANTS_FAR_M));
}
