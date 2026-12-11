//! An area's sun (`level_data::area::Sun`): the light of a room's model that
//! reaches `shadows::SUN_RADIUS` or more, far over the level, whose shadows
//! the sun's own tiles cast (`shadows`). A mod may set `[sun]` in
//! `areas/<module>.toml`, in place of the game's. The scene's lights take it
//! in place of the game's sun, or as a sun of its own in an area that has
//! none (`scene`).

use bevy::math::Vec3;
use level_data::area::Sun;

use crate::level_data::LevelData;
use crate::scene::{placement, to_mat4};
use crate::viewer::Placed;

/// The sun set for `module` in `level_data`, if any.
pub fn of_area(level_data: &LevelData, module: &str) -> Option<Sun> {
    level_data.area(module).and_then(|area| area.sun.clone())
}

/// The game's sun among `models` (game space): the first light of a model
/// that reaches `shadows::SUN_RADIUS` or more and lights more than its
/// ambient, as the scene gathers its lights.
pub fn found(models: &[Placed]) -> Option<Sun> {
    for placed in models {
        let frame = placement(placed);
        for light in &placed.ir.lights {
            if light.radius < crate::shadows::SUN_RADIUS || light.ambient_only {
                continue;
            }
            let local = to_mat4(&placed.ir.nodes[light.node].world).transform_point3(Vec3::ZERO);
            return Some(Sun {
                at: frame.transform_point3(local).to_array(),
                colour: light.color,
                multiplier: light.multiplier,
                radius: light.radius,
            });
        }
    }
    None
}
