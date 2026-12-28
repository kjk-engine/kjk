//! The arms and the legs of a drawn body, for a view that holds a hand or a foot to a place, such
//! as the hands of a rider to the handles of a bike. Only the drawing changes. The simulation
//! does not know where a hand is.
//!
//! Every body with a human shape has the component [`Limbs`] at its root (`cast`). A limb has two
//! bones, and [`Limb::reach`] bends them so that the end of the limb comes to a place in the space
//! of the model. A place that is too far away only straightens the limb.

use asset_odyssey::model::ModelIr;
use bevy::prelude::*;

use crate::transforms::Transforms;

/// The nodes of an arm, for the left and the right side: the shoulder, the elbow, the wrist, and
/// the hook in the palm that holds a weapon.
const ARMS: [[&str; 4]; 2] = [
    ["lbicep_g", "lforearm_g", "lhand_g", "lhand"],
    ["rbicep_g", "rforearm_g", "rhand_g", "rhand"],
];
/// The nodes of a leg: the hip, the knee and the ankle.
const LEGS: [[&str; 3]; 2] = [
    ["lthigh_g", "lshin_g", "lfoot_g"],
    ["rthigh_g", "rshin_g", "rfoot_g"],
];

/// Which way an elbow and a knee go when the limb was straight. A body looks along its Y axis.
/// The length, in metres, says how much a limb has to be bent to keep its own side.
const ELBOW: Vec3 = Vec3::new(0.0, -0.005, -0.02);
const KNEE: Vec3 = Vec3::new(0.0, 0.02, 0.005);

/// The hands and the feet of a body. The left one is first.
#[derive(Component, Debug, Clone)]
pub struct Limbs {
    pub hands: [Option<Limb>; 2],
    pub feet: [Option<Limb>; 2],
}

/// An arm or a leg.
#[derive(Debug, Clone)]
pub struct Limb {
    /// The nodes from the root of the model down to the last joint. Each hangs from the one
    /// before it.
    path: Vec<Entity>,
    /// The places of the three joints in `path`.
    joints: [usize; 3],
    end: End,
    /// Which way the middle joint goes when the limb was straight.
    hang: Vec3,
}

/// What of a limb comes to the wanted place.
#[derive(Debug, Clone, Copy)]
enum End {
    /// The palm, as it lies from the wrist. The hand turns along with the forearm.
    Palm(Vec3),
    /// The sole, which is this far under the ankle, in metres. The foot keeps its turn.
    Sole(f32),
}

impl Limbs {
    /// The limbs of a body with the model `model`, whose nodes are the entities `nodes`. There is
    /// nothing for a model without any of them, such as a beast or a droid on wheels.
    pub fn of(model: &ModelIr, nodes: &[Entity]) -> Option<Self> {
        let find = |name: &str| {
            let mut all = model.nodes.iter();
            all.position(|node| node.name.eq_ignore_ascii_case(name))
        };
        let place = |node: usize| {
            let [.., at] = model.nodes[node].world;
            Vec3::new(at[0], at[1], at[2])
        };
        let limb = |names: [&str; 3], end: &dyn Fn(usize) -> End, hang: Vec3| {
            let [first, middle, last] = names.map(find);
            let (first, middle, last) = (first?, middle?, last?);
            let mut path = vec![last];
            // A model has no more nodes in one line than it has nodes.
            while let Some(parent) = path.last().and_then(|at| model.nodes[*at].parent) {
                if path.len() > model.nodes.len() {
                    return None;
                }
                path.push(parent);
            }
            path.reverse();
            let joint = |node: usize| path.iter().position(|at| *at == node);
            let joints = [joint(first)?, joint(middle)?, joint(last)?];
            if joints[0] >= joints[1] || joints[1] >= joints[2] {
                return None;
            }
            let path = path.iter().map(|at| nodes.get(*at).copied());
            Some(Limb {
                path: path.collect::<Option<_>>()?,
                joints,
                end: end(last),
                hang,
            })
        };
        let palm = |hook: &str, wrist: usize| {
            let hook = find(hook).filter(|hook| model.nodes[*hook].parent == Some(wrist));
            let at = hook.map_or(Vec3::ZERO, |hook| {
                Vec3::from_array(model.nodes[hook].translation)
            });
            End::Palm(at)
        };
        let hands = ARMS.map(|[shoulder, elbow, wrist, hook]| {
            limb([shoulder, elbow, wrist], &|wrist| palm(hook, wrist), ELBOW)
        });
        let sole = |ankle: usize| End::Sole(place(ankle).z.max(0.0));
        let feet = LEGS.map(|leg| limb(leg, &sole, KNEE));
        let has_any = hands.iter().chain(&feet).any(Option::is_some);
        has_any.then_some(Self { hands, feet })
    }
}

impl Limb {
    /// Where the shoulder or the hip is now, in the space of the model.
    pub fn root<T: Transforms>(&self, transforms: &T) -> Option<Vec3> {
        let mut above = Transform::IDENTITY;
        for node in &self.path[..=self.joints[0]] {
            above = above.mul_transform(*transforms.read(*node)?);
        }
        Some(above.translation)
    }

    /// Bends the limb so that its end comes to `wanted`, in the space of the model. `share` is
    /// how much of the way it goes, from 0 to 1.
    pub fn reach<T: Transforms>(&self, wanted: Vec3, share: f32, transforms: &mut T) {
        if share <= 0.0 {
            return;
        }
        let mut stands = Vec::with_capacity(self.path.len());
        let mut above = Transform::IDENTITY;
        for node in &self.path {
            let Some(own) = transforms.read(*node) else {
                return;
            };
            above = above.mul_transform(*own);
            stands.push(above);
        }
        let [first, middle, last] = self.joints;
        let (end, goal) = match self.end {
            End::Palm(palm) => (stands[last].transform_point(palm), wanted),
            End::Sole(high) => (stands[last].translation, wanted + Vec3::Z * high),
        };
        let bends = asset_ja::rig::two_bone(
            [stands[first].translation, stands[middle].translation, end],
            end.lerp(goal, share.min(1.0)),
            self.hang,
            None,
        );
        let Some([upper, lower]) = bends else {
            return;
        };
        // The nodes between two joints turn along with the bone that they are on.
        let on_upper = |at: usize| upper * stands[at].rotation;
        let on_lower = |at: usize| lower * upper * stands[at].rotation;
        let above_first = match first.checked_sub(1) {
            Some(at) => stands[at].rotation,
            None => Quat::IDENTITY,
        };
        let mut turn = |at: usize, own: Quat| {
            if let Some(node) = transforms.write(self.path[at]) {
                node.rotation = own.normalize();
            }
        };
        turn(first, above_first.inverse() * on_upper(first));
        turn(middle, on_upper(middle - 1).inverse() * on_lower(middle));
        if matches!(self.end, End::Sole(_)) {
            turn(last, on_lower(last - 1).inverse() * stands[last].rotation);
        }
    }

    /// Where the end of the limb is now, in the space of the model.
    #[cfg(feature = "probes")]
    pub fn end<T: Transforms>(&self, transforms: &T) -> Option<Vec3> {
        let mut above = Transform::IDENTITY;
        for node in &self.path {
            above = above.mul_transform(*transforms.read(*node)?);
        }
        Some(match self.end {
            End::Palm(palm) => above.transform_point(palm),
            End::Sole(high) => above.translation - Vec3::Z * high,
        })
    }
}
