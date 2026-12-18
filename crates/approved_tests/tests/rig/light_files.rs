//! An area's light file (`game::fitted_lights`): its changes find the game's
//! lights by place, its stand-ins give way to a lamp the game already
//! lights, and a change reaches a stand-in by its lamp.
//!
//! Moved 2026-12-15 from the unit tests inside the game, awaiting approval.
//! Built only with `--features rig`, as it reads the game's rendering hub.

use game_render::fitted_lights::{Light, remaster_lights};
use glam::Vec3;

fn lamp(at: Vec3) -> Light {
    Light {
        at,
        colour: Vec3::ONE,
        radius: 5.0,
        way: Vec3::ZERO,
        half: 0.0,
        aim: Vec3::ZERO,
        cone: 0.0,
        air: 1.0,
        bright: false,
    }
}

const FILE: &str = r#"
[[change]]
texture = "lamp"
near = [0, 0, 0]
within = 3
reach = 8
strength = 2
reason = "test"

[[placed]]
instead_of = "lamp"
at = [10, 0, 0]
colour = [1, 1, 1]
radius = 5
reason = "a stand-in for a lamp the game gives no light"

[[placed]]
instead_of = "lamp"
at = [1, 0, 0]
colour = [1, 1, 1]
radius = 5
reason = "a stand-in for a lamp the game already lights"

[[placed]]
at = [0, 0, 20]
colour = [1, 0, 0]
radius = 4
reason = "an added light"
"#;

#[test]
fn changes_find_lights_by_place_and_stand_ins_give_way() {
    let mut lights = vec![
        lamp(Vec3::ZERO),
        lamp(Vec3::new(1.0, 0.0, 0.0)),
        lamp(Vec3::new(30.0, 0.0, 0.0)),
    ];
    let mut sources = vec!["lamp".to_string(), "lamp".to_string(), "lamp".to_string()];
    remaster_lights("test", FILE, &mut lights, &mut sources);
    // The lamp at x 1 lights itself, so its stand-in is left out.
    assert_eq!(lights.len(), 5);
    assert_eq!(sources[3], "lamp");
    assert_eq!(sources[4], "remaster");
    // The change reaches the two lamps within 3 m, and not the one 30 m off.
    assert_eq!(
        (lights[0].radius, lights[0].colour),
        (8.0, Vec3::splat(2.0))
    );
    assert_eq!(lights[1].radius, 8.0);
    assert_eq!(lights[2].radius, 5.0);
    // The stand-in at x 10 is outside the change, and the added light keeps its own values.
    assert_eq!(
        (lights[3].at, lights[3].radius),
        (Vec3::new(10.0, 0.0, 0.0), 5.0)
    );
    assert_eq!((lights[4].colour, lights[4].radius), (Vec3::X, 4.0));
}

#[test]
fn a_change_reaches_a_stand_in_by_its_lamp() {
    let text = r#"
[[placed]]
instead_of = "lamp"
at = [10, 0, 0]
colour = [1, 1, 1]
radius = 5

[[change]]
texture = "lamp"
near = [10, 0, 0]
reach = 8
"#;
    let (mut lights, mut sources) = (Vec::new(), Vec::new());
    remaster_lights("test", text, &mut lights, &mut sources);
    assert_eq!(lights.len(), 1);
    assert_eq!(lights[0].radius, 8.0);
}
