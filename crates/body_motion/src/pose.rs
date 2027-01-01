//! A posed skeleton: every joint under its parent and in the model's space.

use std::sync::Arc;

use asset_odyssey::model::ModelIr;
use glam::{Quat, Vec3};

pub use body_fit::{Joint, locals};

/// The joints of a model: how they hang together and how they rest.
#[derive(Debug, Clone)]
pub struct Skeleton {
    pub names: Vec<String>,
    pub parents: Vec<Option<usize>>,
    /// Every joint after its parent.
    order: Vec<usize>,
    pub rest: Vec<Joint>,
    pub rest_global: Vec<Joint>,
}

impl Skeleton {
    pub fn of(ir: &ModelIr) -> Skeleton {
        let parents: Vec<Option<usize>> = ir.nodes.iter().map(|n| n.parent).collect();
        let rest: Vec<Joint> = ir
            .nodes
            .iter()
            .map(|n| {
                let q = Quat::from_array(n.rotation);
                Joint {
                    at: Vec3::from_array(n.translation),
                    turn: if q.length_squared() > 1e-8 {
                        q.normalize()
                    } else {
                        Quat::IDENTITY
                    },
                }
            })
            .collect();
        let mut skeleton = Skeleton {
            names: ir
                .nodes
                .iter()
                .map(|n| n.name.to_ascii_lowercase())
                .collect(),
            order: order(&parents),
            parents,
            rest_global: Vec::new(),
            rest,
        };
        skeleton.rest_global = Pose::new(&skeleton, skeleton.rest.clone()).global;
        skeleton
    }

    pub fn len(&self) -> usize {
        self.rest.len()
    }

    /// The joints on the way from `top` down to each of `ends`, each after
    /// its parent.
    pub fn limb(&self, top: usize, ends: &[usize]) -> Arc<[usize]> {
        let mut on = vec![false; self.len()];
        for &end in ends {
            let mut at = Some(end);
            while let Some(n) = at.filter(|&n| !on[n]) {
                on[n] = true;
                at = self.parents[n].filter(|_| n != top);
            }
        }
        self.order.iter().copied().filter(|&n| on[n]).collect()
    }

    pub fn is_empty(&self) -> bool {
        self.rest.is_empty()
    }

    /// The joint `name` (lower case).
    pub fn joint(&self, name: &str) -> Option<usize> {
        self.names.iter().position(|n| n == name)
    }
}

/// The indices of `parents`, every one after its parent. A joint in a circle
/// is left out.
pub fn order(parents: &[Option<usize>]) -> Vec<usize> {
    let mut order = Vec::with_capacity(parents.len());
    let mut listed = vec![false; parents.len()];
    loop {
        let before = order.len();
        for (n, parent) in parents.iter().enumerate() {
            if !listed[n] && parent.is_none_or(|p| listed.get(p).copied().unwrap_or(true)) {
                listed[n] = true;
                order.push(n);
            }
        }
        if order.len() == before {
            return order;
        }
    }
}

/// One moment of a skeleton.
#[derive(Debug, Clone)]
pub struct Pose<'a> {
    skeleton: &'a Skeleton,
    /// The only joints that `update` works out, each after its parent, in a
    /// pose that tries something with one limb.
    limb: Option<Arc<[usize]>>,
    pub local: Vec<Joint>,
    pub global: Vec<Joint>,
}

impl<'a> Pose<'a> {
    pub fn new(skeleton: &'a Skeleton, local: Vec<Joint>) -> Pose<'a> {
        let global = vec![Joint::IDENTITY; local.len()];
        let mut pose = Pose {
            skeleton,
            limb: None,
            local,
            global,
        };
        pose.update();
        pose
    }

    /// Works out every joint's place in the model from its place under its
    /// parent.
    pub fn update(&mut self) {
        let limb = self.limb.clone();
        for &n in limb.as_deref().unwrap_or(&self.skeleton.order) {
            let local = self.local[n];
            self.global[n] = match self.skeleton.parents[n].and_then(|p| self.global.get(p)) {
                Some(parent) => parent.then(local),
                None => local,
            };
        }
    }

    /// A copy to try something with the joints of `limb` alone.
    pub fn trial(&self, limb: &Arc<[usize]>) -> Pose<'a> {
        Pose {
            limb: Some(limb.clone()),
            ..self.clone()
        }
    }

    /// Takes the limb of a trial back to `pose`.
    pub fn again(&mut self, pose: &Pose) {
        for &n in self.limb.iter().flat_map(|limb| limb.iter()) {
            self.local[n] = pose.local[n];
            self.global[n] = pose.global[n];
        }
    }

    fn above(&self, joint: usize) -> Joint {
        self.skeleton.parents[joint]
            .and_then(|p| self.global.get(p).copied())
            .unwrap_or(Joint::IDENTITY)
    }

    /// Turns a joint to `turn` in the model's space. What hangs under it
    /// follows with the next `update`.
    pub fn turn(&mut self, joint: usize, turn: Quat) {
        self.local[joint].turn = (self.above(joint).turn.inverse() * turn).normalize();
    }

    /// Moves a joint by `by` in the model's space.
    pub fn shift(&mut self, joint: usize, by: Vec3) {
        let by = self.above(joint).turn.inverse() * by;
        self.local[joint].at += by;
    }

    /// Puts a joint that carries no others at a place in the model.
    pub fn put(&mut self, joint: usize, place: Joint) {
        self.local[joint] = self.above(joint).inverse().then(place);
        self.global[joint] = place;
    }

    /// A joint under its parent at rest.
    pub fn rest(&self, joint: usize) -> Joint {
        self.skeleton.rest[joint]
    }

    pub fn at(&self, joint: usize) -> Vec3 {
        self.global[joint].at
    }
}

/// 0 at `from`, 1 at `to`, and gentle at both ends. `from` may be larger.
pub fn smooth(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The share of the way that something goes in `step` seconds which goes 63%
/// of it in `time` seconds.
pub fn eased(step: f32, time: f32) -> f32 {
    1.0 - (-step.max(0.0) / time.max(1e-4)).exp()
}
