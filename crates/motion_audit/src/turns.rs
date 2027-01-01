//! How far each joint of the bodies turns in the clips, for the shape of the
//! skin around the joints.

use std::fmt::Write as _;

use glam::{Affine3A, Quat, Vec3};
use serde::Serialize;

use crate::figure::Figure;

/// A bone, the bone that carries it, and the joints that the axis of its
/// twist runs through.
const JOINTS: [(&str, &str, [&str; 2]); 10] = [
    ("collar_g", "torsoupr_g", ["collar_g", "bicep_g"]),
    ("bicep_g", "collar_g", ["bicep_g", "forearm_g"]),
    ("bicepl_g", "bicep_g", ["bicep_g", "forearm_g"]),
    ("forearm_g", "bicepl_g", ["forearm_g", "hand_g"]),
    ("hand_g", "forearm_g", ["forearm_g", "hand_g"]),
    ("thigh_g", "pelvis_g", ["thigh_g", "shin_g"]),
    ("shin_g", "thigh_g", ["shin_g", "foot_g"]),
    ("foot_g", "shin_g", ["shin_g", "foot_g"]),
    ("foott_g", "foot_g", ["foot_g", "foott_g"]),
    ("pelvis_g", "torso_g", ["pelvis_g", "torsoupr_g"]),
];

/// The turn of one joint away from its rest, in the model's space at rest.
#[derive(Debug, Clone)]
pub struct Turn {
    pub bone: &'static str,
    pub side: char,
    /// Degrees about the bone, and of the bone.
    pub twist: f32,
    pub swing: f32,
}

/// Splits `q` into a turn of the axis and a turn about it (first the twist,
/// then the swing).
pub fn split(q: Quat, axis: Vec3) -> (Quat, Quat) {
    let along = Vec3::new(q.x, q.y, q.z).dot(axis);
    let twist = Quat::from_xyzw(axis.x * along, axis.y * along, axis.z * along, q.w);
    let twist = if twist.length_squared() > 1e-10 {
        twist.normalize()
    } else {
        Quat::IDENTITY
    };
    ((q * twist.inverse()).normalize(), twist)
}

fn degrees(q: Quat, axis: Vec3) -> f32 {
    let q = if q.w < 0.0 { -q } else { q };
    2.0 * Vec3::new(q.x, q.y, q.z).dot(axis).atan2(q.w).to_degrees()
}

/// Where the bones of a body are in many moments, for the fit of its skin.
#[derive(Debug, Clone, Serialize)]
pub struct Poses {
    pub names: Vec<String>,
    /// Each bone's place and turn (x, y, z, w) in the model's space.
    pub rest: Vec<[f32; 7]>,
    /// What takes the skin into each bone's space (three columns and the
    /// place), if the bone carries skin.
    pub binds: Vec<Option<[f32; 12]>>,
    pub moments: Vec<Vec<[f32; 7]>>,
}

/// The bones that clips move.
pub fn bones(figure: &Figure) -> Vec<(String, usize)> {
    (figure.ir.nodes.iter().enumerate())
        .map(|(i, node)| (node.name.to_ascii_lowercase(), i))
        .filter(|(name, _)| name.ends_with("_g") && !body_motion::solid::helper(name))
        .collect()
}

/// What takes the skin into the space of a bone. The skin of the forearm
/// hangs from helper bones alone. Its pose node knows how the forearm stands
/// at rest against the pose of the mesh, and the bind of the first helper is
/// a plain shift to the elbow.
pub fn bind(figure: &Figure, node: usize) -> Option<Affine3A> {
    figure.bind(node).or_else(|| {
        let name = figure.ir.nodes[node].name.to_ascii_lowercase();
        let side = name.strip_suffix("forearm_g")?;
        let elbow = -figure
            .bind(figure.node(&format!("{side}hlp_fore0_g"))?)?
            .translation;
        let rest = figure.rest_nodes();
        let mut way = rest[figure.node(&format!("{side}hlp_meshf_g"))?];
        way.translation -= way.matrix3 * elbow;
        Some(rest[node].inverse() * way)
    })
}

pub fn places(figure: &Figure, nodes: &[Affine3A]) -> Vec<[f32; 7]> {
    (bones(figure).into_iter())
        .map(|(_, i)| {
            let (_, turn, at) = nodes[i].to_scale_rotation_translation();
            [at.x, at.y, at.z, turn.x, turn.y, turn.z, turn.w]
        })
        .collect()
}

/// Every joint of one moment.
pub fn turns(figure: &Figure, rest: &[Affine3A], nodes: &[Affine3A]) -> Vec<Turn> {
    let mut found = Vec::new();
    for (bone, carrier, line) in JOINTS {
        for side in ['l', 'r'] {
            let named = |name: &str| {
                figure
                    .node(&format!("{side}{name}"))
                    .or_else(|| (side == 'r').then(|| figure.node(name)).flatten())
            };
            let (Some(b), Some(c), Some(from), Some(to)) =
                (named(bone), named(carrier), named(line[0]), named(line[1]))
            else {
                continue;
            };
            let way = |i: usize| nodes[i] * rest[i].inverse();
            let q = Quat::from_mat3a(&(way(c).inverse() * way(b)).matrix3).normalize();
            let axis =
                Vec3::from(rest[to].translation - rest[from].translation).normalize_or_zero();
            let (swing, twist) = split(q, axis);
            found.push(Turn {
                bone,
                side,
                twist: degrees(twist, axis),
                swing: swing.angle_between(Quat::IDENTITY).to_degrees(),
            });
        }
    }
    found
}

/// The spread of every joint's twist and swing.
pub fn spread(all: &[Turn]) -> String {
    let mut text = String::new();
    for (bone, ..) in JOINTS {
        for side in ['l', 'r'] {
            let mine: Vec<&Turn> = all
                .iter()
                .filter(|t| t.bone == bone && t.side == side)
                .collect();
            if mine.is_empty() {
                continue;
            }
            let at = |of: &dyn Fn(&Turn) -> f32| {
                let mut values: Vec<f32> = mine.iter().map(|t| of(t)).collect();
                values.sort_by(f32::total_cmp);
                [0.001, 0.02, 0.1, 0.5, 0.9, 0.98, 0.999]
                    .map(|share| {
                        format!(
                            "{:5.0}",
                            values[((values.len() - 1) as f32 * share) as usize]
                        )
                    })
                    .join(" ")
            };
            let _ = writeln!(
                text,
                "{side}{bone:10} twist {}   swing {}",
                at(&|t| t.twist),
                at(&|t| t.swing)
            );
        }
    }
    text
}
