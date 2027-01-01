//! The soft movement of the chest and of the buttocks as four bones.
//!
//! Studio writes the movement into the points of the meshes
//! (`soft_body::SoftBodySolver::apply_to_mesh`). The game does not do that,
//! because many characters share one mesh there. Here a dressed body gets four
//! more bones, one for each side of the chest and of the buttocks. Each bone
//! hangs on the bone that carried its points before, and takes a share of
//! their weight that is as large as the weight in the file of the soft points
//! (`<name>.kjkphys`). While the four bones rest, the body looks as before.

use std::ops::Range;

use asset_odyssey::model::{MeshIr, ModelIr, NodeIr};
use glam::Mat4;

use crate::dressing::to_mat4;
use crate::soft_body::{
    SoftBodyBodyParams, SoftBodyChestFit, SoftBodySettings, SoftBodyWeightBank,
};

/// The names of the bones, in the order of the parts in
/// `SoftBodyMeshWeights::weights`.
pub const BONES: [&str; 4] = [
    "soft_breast_l",
    "soft_breast_r",
    "soft_glute_l",
    "soft_glute_r",
];

/// The bone of the body that each of them hangs on.
pub const CARRIERS: [&str; 4] = ["torsoupr_g", "torsoupr_g", "pelvis_g", "pelvis_g"];

/// A share below this moves a point by less than 0.1 millimetres.
const LEAST: f32 = 0.004;

/// A point has at most four bones. When it has four already, the bone with the
/// smallest share makes room, but only up to this share.
const SPARED: f32 = 0.08;

/// What moves on a dressed body.
#[derive(Debug, Clone)]
pub struct Swing {
    /// The numbers of the four bones among the nodes of the model, and of the
    /// bones that carry them.
    pub bones: [usize; 4],
    pub carriers: [usize; 4],
    /// The matrices that take a point of the meshes at rest into the space of
    /// each carrier.
    pub binds: [Mat4; 4],
    /// How large and firm the parts are, and how the clothes hold them.
    pub params: SoftBodyBodyParams,
    /// How many points move.
    pub points: usize,
}

/// The numbers that the movement depends on. `weight` gives the weight of a
/// channel of the body's bank, and `fit` says how the clothes hold the chest.
pub fn params(
    female: bool,
    fit: &str,
    weight: impl Fn(&str) -> f32,
    settings: SoftBodySettings,
) -> SoftBodyBodyParams {
    // A slider goes from the value at rest to 0 or to 1.
    let share = |rest: f32, name: &str| {
        let more = weight(&format!("macro:{name}:max")) * (1.0 - rest);
        (rest + more - weight(&format!("macro:{name}:min")) * rest).clamp(0.0, 1.0)
    };
    SoftBodyBodyParams {
        is_female: female,
        cupsize: share(0.65, "cupsize"),
        firmness: share(0.85, "firmness"),
        glute_volume: weight("bipolar:glute_volume:pos") - weight("bipolar:glute_volume:neg"),
        chest_fit: SoftBodyChestFit::from_str_lossy(fit),
        // Only stiff armour would stop the buttocks, and there is none.
        lower_armored: false,
        settings,
    }
}

/// Adds the four bones to the packed model `ir`, whose points still have the
/// numbers of the files. For each range of meshes, `banks` has the file of the
/// soft points. None when nothing on the body can move.
pub fn add_bones(
    ir: &mut ModelIr,
    banks: &[(&SoftBodyWeightBank, Range<usize>)],
    params: SoftBodyBodyParams,
) -> Option<Swing> {
    let mut carriers = [0; 4];
    let mut binds = [Mat4::IDENTITY; 4];
    for (part, name) in CARRIERS.iter().enumerate() {
        let node = ir.node_index(name)?;
        carriers[part] = node;
        let skins = || ir.meshes.iter().filter_map(|mesh| mesh.skin.as_ref());
        binds[part] = skins().find_map(|skin| {
            let at = skin.joints.iter().position(|joint| *joint == node)?;
            Some(to_mat4(skin.inverse_binds.get(at)?))
        })?;
    }
    let first = ir.nodes.len();
    let bones = [first, first + 1, first + 2, first + 3];
    let mut points = 0;
    for (bank, at) in banks {
        for number in at.clone() {
            let Some(mesh) = ir.meshes.get_mut(number) else {
                continue;
            };
            let name = &ir.nodes[mesh.node].name;
            let soft = (bank.meshes.iter())
                .find(|soft| soft.node_name.eq_ignore_ascii_case(name) && !soft.indices.is_empty());
            // Weights for another version of the model fit nothing.
            let Some(soft) = soft.filter(|soft| soft.vert_count as usize == mesh.positions.len())
            else {
                continue;
            };
            let shares = soft
                .indices
                .iter()
                .copied()
                .zip(soft.weights.iter().copied());
            points += hand_over(mesh, (&bones, &carriers), shares);
        }
    }
    if points == 0 {
        return None;
    }
    for (part, name) in BONES.iter().enumerate() {
        let carrier = &ir.nodes[carriers[part]];
        let bone = NodeIr {
            name: (*name).to_string(),
            parent: Some(carriers[part]),
            translation: [0.0; 3],
            rotation: [0.0, 0.0, 0.0, 1.0],
            world: carrier.world,
            animated: false,
        };
        ir.nodes.push(bone);
    }
    Some(Swing {
        bones,
        carriers,
        binds,
        params,
        points,
    })
}

/// Moves weight from the carriers to the four bones on one mesh. `shares` has
/// the numbers of the points and their weights in the file. Returns how many
/// points got a new bone.
fn hand_over(
    mesh: &mut MeshIr,
    (bones, carriers): (&[usize; 4], &[usize; 4]),
    shares: impl Iterator<Item = (u32, [u8; 4])>,
) -> usize {
    let Some(skin) = &mut mesh.skin else {
        return 0;
    };
    // The places of the carriers and of the new bones among the joints of this
    // mesh. A new bone rests like its carrier.
    let from = carriers.map(|node| skin.joints.iter().position(|joint| *joint == node));
    let mut to: [Option<u16>; 4] = [None; 4];
    let mut points = 0;
    for (point, soft) in shares {
        let point = point as usize;
        let (Some(joints), Some(weights)) = (
            skin.vertex_joints.get_mut(point),
            skin.vertex_weights.get_mut(point),
        ) else {
            continue;
        };
        let mut moved = false;
        for part in 0..4 {
            let wanted = f32::from(soft[part]) / 255.0;
            let Some(from) = from[part].filter(|_| wanted >= LEAST) else {
                continue;
            };
            let has = |slot: &usize| usize::from(joints[*slot]) == from && weights[*slot] > 0.0;
            let Some(old) = (0..4).find(has) else {
                continue;
            };
            let share = wanted.min(weights[old]);
            if share < LEAST {
                continue;
            }
            let new = if weights[old] - share < LEAST {
                old
            } else if let Some(free) = (0..4).find(|&slot| weights[slot] <= 0.0) {
                free
            } else {
                let least = (0..4)
                    .filter(|&slot| slot != old)
                    .min_by(|&a, &b| weights[a].total_cmp(&weights[b]));
                let Some(least) = least.filter(|&slot| weights[slot] < share.min(SPARED)) else {
                    continue;
                };
                weights[old] += std::mem::take(&mut weights[least]);
                least
            };
            let bone = *to[part].get_or_insert_with(|| {
                skin.joints.push(bones[part]);
                skin.inverse_binds.push(skin.inverse_binds[from]);
                if let Some(rest) = skin.rest_inverse_binds.get(from).copied() {
                    skin.rest_inverse_binds.push(rest);
                }
                (skin.joints.len() - 1) as u16
            });
            match new == old {
                true => joints[old] = bone,
                false => {
                    weights[old] -= share;
                    weights[new] = share;
                    joints[new] = bone;
                }
            }
            moved = true;
        }
        points += usize::from(moved);
    }
    points
}
