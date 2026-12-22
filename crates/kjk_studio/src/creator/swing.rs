//! The soft movement of the chest and of the buttocks. The skin and the
//! clothes on it swing together: every point of a garment has the weights of
//! the skin below it, so the distance between the two stays the same.

use std::sync::Arc;

use asset_odyssey::model::ModelIr;
use bevy::math::Mat4;
use bevy::mesh::{Mesh, VertexAttributeValues};
use bevy::prelude::{Assets, GlobalTransform, Query};
use character_gen::dressing::{level_of, to_mat4};
use character_gen::soft_body::{
    SoftBodyBodyParams, SoftBodyChestFit, SoftBodyMeshWeights, SoftBodySettings, SoftBodySolver,
    SoftBodyWeightBank, slopes_of,
};
use kjk_game::scene::SceneContent;

use super::Creator;
use super::clothes::Dressed;

/// Gravity in the space of the body's meshes for a person who stands upright.
const UPRIGHT: [f32; 3] = [0.0, 0.0, -9.81];

/// One mesh with points that swing.
struct Part {
    /// Its number among the meshes of the body.
    mesh: usize,
    weights: SoftBodyMeshWeights,
    /// How fast the weights grow along the surface, at each of the points.
    slopes: Vec<[[f32; 3]; 4]>,
}

/// The parts of a dressed body that swing.
#[derive(Default)]
pub(super) struct Swing {
    parts: Vec<Part>,
    /// The window shows the parts away from their places at rest.
    away: bool,
}

/// The bones that carry the chest and the hips now, as matrices that take a
/// point of the body's meshes at rest to its place in the world.
pub(crate) struct Carriers {
    pub(crate) chest: Mat4,
    pub(crate) hips: Mat4,
}

impl Swing {
    /// Finds the points that swing on a dressed body. The smaller models do
    /// not swing, because nobody can see it from so far away.
    pub(super) fn of(
        ir: &ModelIr,
        body: Option<Arc<SoftBodyWeightBank>>,
        dressed: &Dressed,
    ) -> Self {
        let Some(body) = body.filter(|_| level_of(&ir.name).1 == 0) else {
            return Self::default();
        };
        let garments = dressed.outfits.iter().filter_map(|(loaded, at)| {
            let soft = loaded.soft.as_ref()?;
            Some((soft, at.clone()))
        });
        let first = (dressed.outfits.first()).map_or(ir.meshes.len(), |(_, at)| at.start);
        let mut parts = Vec::new();
        for (bank, at) in std::iter::once((&*body, 0..first)).chain(garments) {
            let found: Vec<(usize, &SoftBodyMeshWeights)> = at
                .filter_map(|mesh| {
                    let part = &ir.meshes[mesh];
                    let name = &ir.nodes[part.node].name;
                    let weights = (bank.meshes.iter()).find(|w| {
                        w.node_name.eq_ignore_ascii_case(name) && !w.indices.is_empty()
                    })?;
                    // Weights for another version of the model fit nothing.
                    (weights.vert_count as usize == part.positions.len()).then_some((mesh, weights))
                })
                .collect();
            let meshes: Vec<_> = (found.iter())
                .map(|(mesh, weights)| {
                    let part = &ir.meshes[*mesh];
                    (part.positions.as_slice(), part.indices.as_slice(), *weights)
                })
                .collect();
            let slopes = slopes_of(&meshes);
            parts.extend(
                (found.into_iter().zip(slopes)).map(|((mesh, weights), slopes)| Part {
                    mesh,
                    weights: weights.clone(),
                    slopes,
                }),
            );
        }
        Self { parts, away: false }
    }

    /// How many points swing.
    pub(super) fn points(&self) -> usize {
        self.parts
            .iter()
            .map(|part| part.weights.indices.len())
            .sum()
    }
}

impl Creator {
    /// Where the chest and the hips are now. None while the character is not
    /// in the scene, or when nothing on it can swing.
    pub(crate) fn carriers(
        &self,
        scene: &SceneContent,
        places: &Query<&GlobalTransform>,
    ) -> Option<Carriers> {
        let rig = self.rig.as_ref()?;
        if rig.swing.parts.is_empty() {
            return None;
        }
        let on = &rig.parts.as_ref()?.body;
        let ir = &scene.0.models.get(on.index)?.ir;
        let of = |name: &str| {
            let node = (ir.nodes.iter()).position(|node| node.name.eq_ignore_ascii_case(name))?;
            let place = places.get(*on.nodes.get(node)?).ok()?;
            // A bone that was spawned in this frame has no place yet.
            if *place == GlobalTransform::IDENTITY {
                return None;
            }
            let bind = (ir.meshes.iter())
                .filter_map(|mesh| mesh.skin.as_ref())
                .find_map(|skin| {
                    let at = skin.joints.iter().position(|joint| *joint == node)?;
                    Some(to_mat4(&skin.inverse_binds[at]))
                })?;
            Some(place.to_matrix() * bind)
        };
        Some(Carriers {
            chest: of("torsoupr_g")?,
            hips: of("pelvis_g")?,
        })
    }

    /// The numbers that the swing depends on: how large and firm the chest
    /// is, and how the clothes hold it.
    pub(crate) fn soft_params(&self, settings: SoftBodySettings) -> SoftBodyBodyParams {
        let person = self.shown();
        let rig = self.rig.as_ref();
        let weight = |channel: &str| {
            rig.and_then(|rig| Some(rig.weights[*rig.bank.channels.get(channel)?]))
                .unwrap_or(0.0)
        };
        // A slider goes from the value at rest to 0 or to 1.
        let share = |rest: f32, name: &str| {
            let more = weight(&format!("macro:{name}:max")) * (1.0 - rest);
            (rest + more - weight(&format!("macro:{name}:min")) * rest).clamp(0.0, 1.0)
        };
        SoftBodyBodyParams {
            is_female: person.gender == super::Gender::Female,
            cupsize: share(0.65, "cupsize"),
            firmness: share(0.85, "firmness"),
            glute_volume: weight("bipolar:glute_volume:pos") - weight("bipolar:glute_volume:neg"),
            chest_fit: SoftBodyChestFit::from_str_lossy(&person.look.fit),
            // Only stiff armour would stop the buttocks, and there is none.
            lower_armored: false,
            settings,
        }
    }

    /// Prepares the solver so that nothing sags on a person who stands.
    pub(crate) fn stand_upright(solver: &mut SoftBodySolver) {
        solver.set_neutral_gravity(UPRIGHT);
    }

    /// Writes the swing into the meshes that the window draws.
    pub(crate) fn show_swing(
        &mut self,
        solver: &SoftBodySolver,
        scene: &SceneContent,
        meshes: &mut Assets<Mesh>,
    ) {
        let Some(rig) = &mut self.rig else { return };
        let Some(on) = rig.parts.as_ref().map(|parts| &parts.body) else {
            return;
        };
        let now = solver.is_non_zero();
        if !now && !rig.swing.away {
            return;
        }
        rig.swing.away = now;
        let Some(ir) = scene.0.models.get(on.index).map(|placed| &placed.ir) else {
            return;
        };
        for part in &rig.swing.parts {
            let own = &ir.meshes[part.mesh];
            let drawn = on.parts.get(part.mesh).and_then(Option::as_ref);
            let Some(mut mesh) = drawn.and_then(|drawn| meshes.get_mut(&drawn.mesh)) else {
                continue;
            };
            if let Some(VertexAttributeValues::Float32x3(out)) =
                mesh.attribute_mut(Mesh::ATTRIBUTE_POSITION)
                && out.len() == own.positions.len()
            {
                solver.apply_to_mesh(&own.positions, out, &part.weights);
            }
            if let Some(VertexAttributeValues::Float32x3(out)) =
                mesh.attribute_mut(Mesh::ATTRIBUTE_NORMAL)
                && out.len() == own.normals.len()
            {
                let (weights, slopes) = (&part.weights, &part.slopes);
                solver.turn_normals(&own.positions, &own.normals, out, weights, slopes);
            }
        }
    }
}
