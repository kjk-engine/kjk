//! The body in other poses than the one at rest.
//!
//! The solver knows the body as a smooth surface through about 1200 points. Next to a
//! bent elbow, hip or knee, and on an upper arm that turns around itself, the skin and the
//! garments bulge out over this surface by up to 12 mm. They would show through the cloth
//! there. So the surface is raised until it covers them in a few other poses too. The belly
//! bulges out in the same way when the thighs come up to the chest, and a skirt can ask for a
//! pose that covers this.

use glam::{Affine3A, Quat, Vec3A};

use super::cut::{Dress, LIMBS, NONE, Skin, Skinned};
use super::pattern::line;
use super::skin::{Field, Loads, measure};

/// A pose of the arms and the legs.
struct Pose {
    /// The angle by which the elbows, the hips and the knees are bent, in radians.
    bend: f32,
    /// How far the upper arms turn around themselves between the shoulder and the elbow, in
    /// radians.
    twist: f32,
    /// How far the upper arms point to the side and to the front, for each metre that they
    /// point down.
    aside: f32,
    ahead: f32,
    /// How far each bone of the back between the hips and the shoulders bends to the front, in
    /// radians.
    curl: f32,
}

const POSES: [Pose; 3] = [
    Pose {
        bend: 0.9,
        twist: 1.0,
        aside: 0.2,
        ahead: 0.0,
        curl: 0.0,
    },
    Pose {
        bend: 0.9,
        twist: -1.0,
        aside: 0.2,
        ahead: 1.0,
        curl: 0.0,
    },
    Pose {
        bend: 1.7,
        twist: 0.0,
        aside: 1.2,
        ahead: -0.2,
        curl: 0.0,
    },
];

/// The thighs at the chest, with a round back, as in a flip. Only the trunk is raised for it, and
/// only for a skirt that asks for `Guide::lap`.
const LAP: Pose = Pose {
    bend: 2.1,
    twist: 0.0,
    aside: 1.2,
    ahead: -0.2,
    curl: 0.35,
};

/// The surface is raised by at most this much, in metres. What lies higher over it belongs
/// to a fold that no smooth surface can follow.
const MOST: f32 = 0.02;

/// The surface comes to lie at least this far above the points of the body, in metres.
const ABOVE: f32 = 0.0015;

/// A point that lies this far below the surface is not looked at again for the same pose,
/// in metres.
const CLEAR: f32 = 0.008;

/// How many times the surface is raised for each pose.
const ROUNDS: u32 = 2;

/// The elbow and the knee lie at this share of the length of the line through the limb.
const MIDDLE: f32 = 0.41;

/// The skeleton as `Pattern` holds it: the nodes with their parents, the bones, and the
/// joints of the lines through the arms and the legs.
pub(super) struct Bones<'a> {
    pub nodes: &'a [(u16, u32)],
    /// For each node that is a helper bone, the node at whose joint it lies, and the share of the
    /// turn there that it takes.
    pub helps: &'a [Option<(usize, f32)>],
    pub bones: &'a [(u16, Affine3A)],
    pub axes: &'a [Vec<Vec<(u16, Vec3A)>>; LIMBS - 1],
    /// The place of each node of the skeleton among the bones.
    pub slot: &'a [u16],
}

/// How a joint turns: the bones that begin there, the turn, and the place of the joint at rest.
type Turn<'a> = (&'a [(u16, Vec3A)], Quat, Vec3A);

impl Bones<'_> {
    /// The matrices of the bones in a pose.
    fn posed(&self, pose: &Pose) -> Vec<Affine3A> {
        // How each joint turns, and where it lies at rest.
        let mut turns: Vec<Turn> = Vec::new();
        for (at, joints) in self.axes.iter().enumerate() {
            let line = line(joints, |_, rest| rest);
            if joints.len() < 3 {
                continue;
            }
            let whole: f32 = line.windows(2).map(|w| w[0].distance(w[1])).sum();
            let mut along = 0.0;
            let (middle, _) = (1..joints.len() - 1)
                .map(|k| {
                    along += line[k - 1].distance(line[k]);
                    (k, (along - MIDDLE * whole).abs())
                })
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .unwrap_or((1, 0.0));
            let upper = (line[middle] - line[0]).normalize_or(Vec3A::NEG_Z);
            let (first, second) = if at < 2 {
                // The forearm goes to the front.
                let side = Vec3A::new(pose.aside * upper.x.signum(), pose.ahead, -1.0).normalize();
                let front = upper.cross(Vec3A::Y).normalize_or(Vec3A::X);
                (
                    Quat::from_rotation_arc(upper.into(), side.into()),
                    Quat::from_axis_angle(front.into(), pose.bend),
                )
            } else {
                // The thigh goes to the front, and the shin hangs down.
                (
                    Quat::from_rotation_x(pose.bend),
                    Quat::from_rotation_x(-pose.bend),
                )
            };
            turns.push((&joints[0], first, line[0]));
            turns.push((&joints[middle], second, line[middle]));
            // The upper arm of some skeletons has a second bone, which turns alone.
            if at < 2 && middle > 1 && pose.twist != 0.0 {
                let twist = Quat::from_axis_angle(upper.into(), pose.twist);
                turns.push((&joints[1], twist, line[1]));
            }
        }
        let back = self.back();
        let mut world: Vec<Affine3A> = Vec::with_capacity(self.nodes.len());
        for (k, &(parent, _)) in self.nodes.iter().enumerate() {
            // The turn of a joint, also when a helper bone stands for the joint in the line.
            let joint = |node: usize| self.helps[node].map_or(node, |(joint, _)| joint);
            let turn_at = |k: usize| {
                turns.iter().find(|(joints, _, _)| {
                    (joints.iter())
                        .any(|(bone, _)| joint(self.bones[usize::from(*bone)].0.into()) == k)
                })
            };
            let helps = self.helps[k].filter(|(joint, _)| turn_at(*joint).is_some());
            let (from, at, share) = match helps {
                Some((joint, share)) => (self.nodes[joint].0, joint, share),
                None => (parent, k, 1.0),
            };
            let above = world
                .get(usize::from(from))
                .copied()
                .unwrap_or(Affine3A::IDENTITY);
            let limb =
                turn_at(at).map(|&(_, turn, middle)| (Quat::IDENTITY.slerp(turn, share), middle));
            let own = limb.or_else(|| {
                let (_, middle) = back.iter().find(|(node, _)| *node == k)?;
                Some((Quat::from_rotation_x(-pose.curl), *middle))
            });
            world.push(own.map_or(above, |(turn, middle)| {
                let turn = Affine3A::from_quat(turn);
                let back = middle - turn.transform_vector3a(middle);
                above * Affine3A::from_translation(back.into()) * turn
            }));
        }
        (self.bones.iter())
            .map(|(node, _)| world[usize::from(*node)])
            .collect()
    }

    /// The bones of the back between the hips and the shoulders, with their places at rest.
    fn back(&self) -> Vec<(usize, Vec3A)> {
        // The way from the first bone of a limb to the root of the skeleton.
        let up = |limb: usize| -> Vec<usize> {
            let Some(&(bone, _)) = self.axes[limb].first().and_then(|joints| joints.first()) else {
                return Vec::new();
            };
            let first = usize::from(self.bones[usize::from(bone)].0);
            std::iter::successors(Some(first), |&k| {
                let parent = usize::from(self.nodes[k].0);
                (parent < k).then_some(parent)
            })
            .skip(1)
            .collect()
        };
        let [left, right, leg] = [0, 1, 2].map(up);
        (left.iter())
            .filter(|k| right.contains(k) && !leg.contains(k))
            .filter_map(|&k| {
                let (_, bind) = self
                    .bones
                    .iter()
                    .find(|(node, _)| usize::from(*node) == k)?;
                Some((k, bind.inverse().translation))
            })
            .collect()
    }

    /// The bones that carry the points of a mesh. A point on a bone that the cloth does not
    /// know has no weight at all.
    fn loads(&self, meshes: [&Skinned; 2]) -> (Loads, Vec<bool>) {
        let (mut loads, mut known) = (Loads::default(), Vec::new());
        for mesh in meshes {
            for (joints, weights) in mesh.joints.iter().zip(&mesh.weights) {
                loads.push(self.slot, joints, weights);
                known.push((joints.iter().zip(weights)).all(|(&joint, &weight)| {
                    weight <= 0.0 || self.slot.get(joint as usize).is_some_and(|&k| k != NONE)
                }));
            }
        }
        (loads, known)
    }

    /// Raises the surface `field` until it covers the points of the body in all poses. The
    /// answer tells how much each of its points was raised. `lap` tells whether `LAP` is one of
    /// them.
    pub(super) fn cover(
        &self,
        skin: &Skin,
        dress: &Dress,
        (field, field_load): (&mut Field, &Loads),
        lap: bool,
    ) -> Vec<f32> {
        let (loads, known) = self.loads([&dress.skin, &dress.worn]);
        let points = || dress.skin.points.iter().chain(&dress.worn.points);
        let mut raised = vec![0.0f32; field.place.len()];
        for pose in POSES.iter().chain(lap.then_some(&LAP)) {
            let bones = self.posed(pose);
            // Each point with the point of the surface below it.
            let mut all: Vec<(Vec3A, usize)> = (points().zip(&skin.home).enumerate())
                .filter(|&(i, (_, &home))| home != NONE && known[i])
                .filter(|(_, (_, home))| pose.curl == 0.0 || skin.limb[usize::from(**home)] == 0)
                .map(|(i, (p, &home))| {
                    let p = loads.matrix(i, &bones).transform_point3a(Vec3A::from(*p));
                    (p, usize::from(home))
                })
                .collect();
            let mut posed = Field::default();
            for (k, n) in field.normal.iter().enumerate() {
                let load = field_load.matrix(k, &bones);
                posed.place.push(load.transform_point3a(field.place[k]));
                (posed.normal).push(load.transform_vector3a(*n).normalize_or(Vec3A::Z));
            }
            for _ in 0..ROUNDS {
                let mut raise = vec![0.0f32; field.place.len()];
                all.retain(|&(p, home)| {
                    let (patch, reach) = (&skin.patch[home], skin.reach[home]);
                    let far = measure(&posed, patch, reach, p).0 + ABOVE;
                    if far <= 0.0005 || far > MOST {
                        return far > -CLEAR;
                    }
                    for &k in patch.iter().take_while(|&&k| k != NONE) {
                        let k = usize::from(k);
                        let way = p - posed.place[k];
                        let side = way - way.dot(posed.normal[k]) * posed.normal[k];
                        if side.length_squared() < (0.62 * reach).powi(2) {
                            raise[k] = raise[k].max(far);
                        }
                    }
                    true
                });
                for (k, up) in raise.into_iter().enumerate() {
                    let up = up.min(MOST - raised[k]);
                    raised[k] += up;
                    field.place[k] += field.normal[k] * up;
                    posed.place[k] += posed.normal[k] * up;
                }
            }
        }
        raised
    }
}
