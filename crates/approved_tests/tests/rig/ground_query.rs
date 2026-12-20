//! The ground query (`game::ground_query`): the strongest layer at a point
//! with its share, its material's sound, dust and print look, the softness,
//! no answer outside the mask or on a face nobody walks on, and no answer
//! under Classic lighting.
//!
//! Built only with `--features rig`, as it reads the game's library.

use std::path::Path;

use glam::Vec2;
use kjk_game::ground::{AreaGround, Ground, GroundMask};
use kjk_game::ground_query::{ground_at, ground_at_any_lighting};
use kjk_game::surface_ground::GroundMaterials;

const TABLE: &str = r#"
[print.loose]
tread = 0

[[ground]]
name = "dune-sand"
soft = 0.8
dust = "sand"
sound = "sand"
print = "loose"
"#;

const FILE: &str = r#"
textures = ["lta_flr01a"]
[[layers]]
name = "sand"
kind = "surface"
material = "dune-sand"
map = [1, 1, 1]
when = "1.5"
[[layers]]
name = "crust"
kind = "surface"
map = [1, 0.5, 0]
when = "0.5"
"#;

fn area() -> AreaGround {
    let table = GroundMaterials::parse(TABLE, Path::new("surface/ground.toml")).unwrap();
    let ground = Ground::parse_with(FILE, Path::new("ground/tat_m18aa.toml"), Some(&table)).unwrap();
    let faces = vec![
        (1u32, [[0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [4.0, 4.0, 0.0]]),
        (1u32, [[0.0, 0.0, 0.0], [4.0, 4.0, 0.0], [0.0, 4.0, 0.0]]),
    ];
    let mask = GroundMask::build(&ground, &faces, &[], None, &[], &[]).unwrap();
    AreaGround {
        ground,
        mask,
        surfaces: None,
        cover: None,
        stamps: None,
    }
}

#[test]
fn names_the_strongest_layer_and_its_material() {
    let g = area();
    let here = ground_at_any_lighting(&g, Vec2::new(2.0, 2.0), 0.0).unwrap();
    assert_eq!(here.layer, 0);
    assert!((here.share - 0.75).abs() < 0.01, "{here:?}");
    assert_eq!(here.second.map(|(l, _)| l), Some(1));
    assert_eq!(here.material.as_deref(), Some("dune-sand"));
    assert_eq!(here.sound, Some(collision::Ground::Sand));
    assert_eq!(here.dust, Some(collision::Ground::Sand));
    assert_eq!(here.print, 1);
    // The sand's 0.8 over three quarters of the weight; the crust has none.
    assert!((here.soft - 0.6).abs() < 0.01, "{here:?}");
    assert_eq!(here.wet, 0.0);
    // Under pool water the ground is soaked.
    assert_eq!(ground_at_any_lighting(&g, Vec2::new(2.0, 2.0), 0.01).unwrap().wet, 1.0);
}

#[test]
fn answers_nothing_outside_the_mask() {
    let g = area();
    assert!(ground_at_any_lighting(&g, Vec2::new(-50.0, 2.0), 0.0).is_none());
    assert!(ground_at_any_lighting(&g, Vec2::new(2.0, 90.0), 0.0).is_none());
}

#[test]
fn answers_nothing_under_classic_lighting() {
    let g = area();
    kjk_game::rolloff::force("classic").unwrap();
    assert!(ground_at(&g, Vec2::new(2.0, 2.0), 0.0).is_none());
    kjk_game::rolloff::force("enhanced").unwrap();
    assert!(ground_at(&g, Vec2::new(2.0, 2.0), 0.0).is_some());
}

#[test]
fn answers_nothing_on_faces_nobody_walks_on() {
    let mut g = area();
    let drawn = vec![
        [[20.0, 0.0, 2.0], [30.0, 0.0, 2.0], [30.0, 4.0, 2.0]],
        [[20.0, 0.0, 2.0], [30.0, 4.0, 2.0], [20.0, 4.0, 2.0]],
    ];
    let faces = vec![
        (1u32, [[0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [4.0, 4.0, 0.0]]),
        (1u32, [[0.0, 0.0, 0.0], [4.0, 4.0, 0.0], [0.0, 4.0, 0.0]]),
    ];
    g.mask = GroundMask::build(&g.ground, &faces, &drawn, None, &[], &[]).unwrap();
    assert!(ground_at_any_lighting(&g, Vec2::new(25.0, 2.0), 0.0).is_none());
    assert!(ground_at_any_lighting(&g, Vec2::new(2.0, 2.0), 0.0).is_some());
}
