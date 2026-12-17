//! The spray the breaking swell throws, from the stretches of the break line
//! that the field's bake finds (`kjk_game::water_field::SprayLine`). They go
//! to the GPU particles (`kjk_game::gpu_particles`) under the name `shore`,
//! only under Enhanced lighting. The shore preset's `spray` (0 to 1) sets how
//! dense and how strong the spray is, and 0 throws none.

use bevy::prelude::*;

use kjk_game::gpu_particles::{Emitter, Emitters, Kind};
use kjk_game::scene::SceneContent;
use kjk_game::water_field::WaterField;

const OWNER: &str = "shore";

/// Puts the drawn area's shore spray in place, or takes it away. The list
/// is written only when it changes, because a write respawns every emitter
/// (`game_render::gpu_particles`), whose drops would then start again.
pub(crate) fn place(
    scene: Option<Res<SceneContent>>,
    lighting: Option<Res<kjk_game::rolloff::LightingMode>>,
    mut emitters: ResMut<Emitters>,
    mut placed: Local<Vec<Emitter>>,
) {
    let enhanced = lighting.is_some_and(|mode| mode.enhanced());
    let field = scene
        .as_ref()
        .and_then(|scene| scene.0.builds.get::<WaterField>())
        .filter(|_| enhanced);
    let wanted = field.map_or_else(Vec::new, |field| of(&field));
    if *placed != wanted {
        debug!("water field: {} spray emitters", wanted.len());
        emitters.set(OWNER, wanted.clone());
        *placed = wanted;
    }
}

/// One emitter per stretch: drops thrown up and toward the shore, which
/// fall back within about a second and a half.
fn of(field: &WaterField) -> Vec<Emitter> {
    let strength = field.params.shore_c.z.clamp(0.0, 1.0);
    if strength <= 0.0 {
        return Vec::new();
    }
    field
        .spray
        .iter()
        .map(|line| {
            let foam = field.params.liquids[line.liquid.min(field.params.liquids.len() - 1)].foam;
            let travel = Vec3::new(line.travel.x, 0.0, line.travel.y);
            let length = line.from.distance(line.to);
            Emitter {
                kind: Kind::Spray,
                from: line.from + Vec3::Y * 0.1,
                to: line.to + Vec3::Y * 0.1,
                radius: 0.6,
                count: (40.0 * strength * length).round().max(1.0) as u32,
                life_s: 1.4,
                velocity: travel * 1.2 + Vec3::Y * 2.2,
                spread: Vec3::new(0.8, 0.7, 0.8),
                gravity: 9.8,
                drag: 0.8,
                wind: 0.4,
                size_m: [0.05, 0.035],
                opacity: 0.3 * (strength * 2.0).min(1.0),
                fade: [0.05, 0.55],
                colour: foam.truncate(),
                forward: 0.7,
                own_light: 0.35,
                streak_s: 0.0,
            }
        })
        .collect()
}
