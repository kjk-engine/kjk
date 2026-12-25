//! The soft movement of the chest and of the buttocks in the game.
//!
//! A dressed hero body has a bone for each side of the chest and of the
//! buttocks (`character_gen::swing`). `swing` runs the solver of
//! `character_gen::soft_body` for every such body near the camera, and turns
//! and moves these four bones. The meshes themselves do not change, so all
//! characters in the same outfit can share them.
//!
//! Only the full model of a body has the bones. A body that shows a smaller
//! model (`body_levels`) is too far away for the movement to be seen, and its
//! solver stops.
//!
//! `KJK_SOFT_BODY=off` turns the movement off, for comparisons. A `dump` tells
//! in `facts.soft_movement` how many bodies can move, and how far each part
//! was from its place at rest at most since the last dump.

use std::sync::{Arc, OnceLock};

use bevy::math::Affine3A;
use bevy::prelude::*;
use bevy::transform::TransformSystems;
use character_gen::soft_body::{REGION_PIVOTS_KOTOR, RegionBoneSample, SoftBodySolver};
use character_gen::swing::Swing;
use console::{DumpDue, DumpFacts};
use kjk_game::remade::Remade;

use crate::body_levels::BodyLevels;

/// Gravity in the space of the body's meshes for a person who stands upright.
const UPRIGHT: [f32; 3] = [0.0, 0.0, -9.81];

/// Gravity in the world.
const GRAVITY: [f32; 3] = [0.0, -9.81, 0.0];

pub struct SoftMovementPlugin;

impl Plugin for SoftMovementPlugin {
    fn build(&self, app: &mut App) {
        if wanted() {
            app.add_systems(PostUpdate, swing.before(TransformSystems::Propagate));
        }
    }
}

fn wanted() -> bool {
    static WANTED: OnceLock<bool> = OnceLock::new();
    *WANTED.get_or_init(|| std::env::var("KJK_SOFT_BODY").as_deref() != Ok("off"))
}

/// On the root of a dressed body whose chest or buttocks can move.
#[derive(Component)]
pub struct Swinging {
    body: Arc<Remade>,
    bones: [Entity; 4],
    carriers: [Entity; 4],
    solver: SoftBodySolver,
    /// The bones are away from their places at rest.
    away: bool,
}

impl Swinging {
    /// For the full model of `body`, whose nodes are the entities `nodes`.
    pub(crate) fn new(body: &Arc<Remade>, nodes: &[Entity]) -> Option<Self> {
        let swing = body.levels.first()?.swing.as_ref()?;
        let find = |of: [usize; 4]| -> Option<[Entity; 4]> {
            Some([
                *nodes.get(of[0])?,
                *nodes.get(of[1])?,
                *nodes.get(of[2])?,
                *nodes.get(of[3])?,
            ])
        };
        Some(Self {
            body: Arc::clone(body),
            bones: find(swing.bones)?,
            carriers: find(swing.carriers)?,
            solver: SoftBodySolver::new(),
            away: false,
        })
    }

    fn swing(&self) -> Option<&Swing> {
        self.body.levels.first()?.swing.as_ref()
    }
}

/// Where a part of the body hangs now. `skin` takes a point of the meshes at
/// rest to its place in the world.
pub fn sample(skin: Affine3A, part: usize) -> RegionBoneSample {
    let place = skin.transform_point3(Vec3::from_array(REGION_PIVOTS_KOTOR[part]));
    let axis = |of: Vec3| skin.transform_vector3(of).normalize_or(of).to_array();
    RegionBoneSample {
        attach_world: place.to_array(),
        world_to_local_rows: [axis(Vec3::X), axis(Vec3::Y), axis(Vec3::Z)],
    }
}

/// The place of the bone of a part on its carrier, whose bind matrix is
/// `bind`.
pub fn on_carrier(solver: &SoftBodySolver, part: usize, bind: Affine3A) -> Transform {
    Transform::from_matrix((bind * solver.bone(part) * bind.inverse()).into())
}

/// Moves the four bones of every body near the camera. The solver sees the
/// places of the last frame, which are the newest ones before the transforms
/// are propagated.
fn swing(
    time: Res<Time>,
    mut bodies: Query<(&BodyLevels, &mut Swinging)>,
    places: Query<&GlobalTransform>,
    mut bones: Query<&mut Transform>,
    mut furthest: Local<[f32; 4]>,
    (mut facts, dump_due): (ResMut<DumpFacts>, Res<DumpDue>),
) {
    if dump_due.0 {
        let near = bodies.iter().filter(|(levels, _)| levels.is_full()).count();
        facts.0.insert(
            "soft_movement".into(),
            serde_json::json!({
                "bodies": bodies.iter().count(),
                "near": near,
                "furthest_mm": std::mem::take(&mut *furthest),
            }),
        );
    }
    for (levels, mut swinging) in &mut bodies {
        let swinging = &mut *swinging;
        if !levels.is_full() {
            if std::mem::take(&mut swinging.away) {
                swinging.solver.reset();
                for bone in swinging.bones {
                    if let Ok(mut at) = bones.get_mut(bone) {
                        *at = Transform::IDENTITY;
                    }
                }
            }
            continue;
        }
        let Some(swing) = swinging.swing() else {
            continue;
        };
        let (binds, params) = (swing.binds.map(Affine3A::from_mat4), swing.params);
        // A bone that was spawned in this frame has no place yet.
        let skins = std::array::from_fn::<_, 4, _>(|part| {
            let place = places.get(swinging.carriers[part]).ok()?;
            (*place != GlobalTransform::IDENTITY).then(|| place.affine() * binds[part])
        });
        let [Some(a), Some(b), Some(c), Some(d)] = skins else {
            continue;
        };
        let samples = [sample(a, 0), sample(b, 1), sample(c, 2), sample(d, 3)];
        swinging.solver.set_neutral_gravity(UPRIGHT);
        (swinging.solver).step(time.delta_secs(), &samples, GRAVITY, &params);
        for (most, now) in furthest.iter_mut().zip(swinging.solver.displacements_mm()) {
            *most = most.max(now);
        }
        let away = swinging.solver.is_non_zero();
        if !away && !swinging.away {
            continue;
        }
        swinging.away = away;
        for (part, bone) in swinging.bones.into_iter().enumerate() {
            if let Ok(mut at) = bones.get_mut(bone) {
                *at = on_carrier(&swinging.solver, part, binds[part]);
            }
        }
    }
}
