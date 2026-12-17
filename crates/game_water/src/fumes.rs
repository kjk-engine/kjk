//! Rising fumes, vapour, and mist emitters placed over coloured liquids from
//! their liquid recipes (`kjk_game::water_field::FumeSource`).
//!
//! They use the existing GPU particles (`kjk_game::gpu_particles::Emitters`)
//! under the owner name `liquids`, only under Enhanced lighting. Classic
//! lighting and areas without liquid fumes spawn nothing.

use bevy::prelude::*;

use kjk_game::gpu_particles::{Emitter, Emitters, Kind};
use kjk_game::scene::SceneContent;
use kjk_game::water_field::WaterField;

const OWNER: &str = "liquids";

/// Places or removes the drawn area's liquid fume emitters. Only writes when
/// the list changes so live puffs do not reset.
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
        debug!("water field: {} liquid fume emitters", wanted.len());
        emitters.set(OWNER, wanted.clone());
        *placed = wanted;
    }
}

fn of(field: &WaterField) -> Vec<Emitter> {
    field
        .fumes
        .iter()
        .filter(|src| src.density > 0.001)
        .map(|src| {
            let span = src.from.distance(src.to).max(1.0);
            let count = (12.0 * src.density * span.min(12.0) / 3.0)
                .round()
                .clamp(2.0, 48.0) as u32;
            let size_start = src.size_m.max(0.4);
            let size_end = size_start * 2.1;
            Emitter {
                kind: Kind::Mist,
                from: src.from + Vec3::Y * 0.12,
                to: src.to + Vec3::Y * 0.12,
                radius: src.radius.max(0.4),
                count,
                life_s: 5.5,
                velocity: Vec3::new(0.0, src.rise.max(0.08), 0.0),
                spread: Vec3::new(0.28, 0.18, 0.28),
                gravity: -0.02,
                drag: 0.45,
                wind: 0.35,
                size_m: [size_start, size_end],
                opacity: (0.24 * src.density).clamp(0.02, 0.32),
                fade: [0.22, 0.55],
                colour: src.colour,
                forward: 0.45,
                own_light: src.glow.clamp(0.0, 1.0),
                streak_s: 0.0,
            }
        })
        .collect()
}
