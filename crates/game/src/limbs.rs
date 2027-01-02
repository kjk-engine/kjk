//! The arms and the legs of a drawn body, for a view that holds a hand or a foot to a place, such
//! as the hands of a rider to the handles of a bike. Only the drawing changes. The simulation
//! does not know where a hand is.
//!
//! Every body with a human shape has the component [`Limbs`] at its root (`cast`). A limb has two
//! bones, and [`Limb::reach`] bends them so that the end of the limb comes to a place in the space
//! of the model. A place that is too far away only straightens the limb.

use asset_odyssey::model::ModelIr;
use bevy::prelude::*;

use crate::scene::to_mat4;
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
        let place = |node: usize| to_mat4(&model.nodes[node].world).w_axis.truncate();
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

/// The probe group `hands and feet`, on a body made here.
#[cfg(feature = "probes")]
pub mod probes {
    use asset_odyssey::model::{IDENTITY, NodeIr};
    use bevy::ecs::system::SystemState;

    use super::*;
    use crate::probe_kit::{Checks, check};

    /// How far an end may be from its place, in metres.
    const NEAR_M: f32 = 0.002;

    /// How high the ankles of the body are over its soles, in metres.
    const ANKLE_M: f32 = 0.1;

    /// The nodes of the body: the name, the parent and the place seen from the parent. The upper
    /// arm is 0.29 m long and the forearm 0.26 m. The palm is 0.08 m from the wrist. The body looks
    /// along its Y axis, and the arms hang down with the elbows a little to the back.
    const NODES: [(&str, Option<usize>, [f32; 3]); 16] = [
        ("root", None, [0.0, 0.0, 0.0]),
        ("torso_g", Some(0), [0.0, 0.0, 1.0]),
        ("lbicep_g", Some(1), [-0.2, 0.0, 0.4]),
        ("lforearm_g", Some(2), [0.0, -0.04, -0.287]),
        ("lhand_g", Some(3), [0.0, 0.05, -0.255]),
        ("lhand", Some(4), [0.0, 0.02, -0.077]),
        ("rbicep_g", Some(1), [0.2, 0.0, 0.4]),
        ("rforearm_g", Some(6), [0.0, -0.04, -0.287]),
        ("rhand_g", Some(7), [0.0, 0.05, -0.255]),
        ("rhand", Some(8), [0.0, 0.02, -0.077]),
        ("lthigh_g", Some(0), [-0.1, 0.0, 0.95]),
        ("lshin_g", Some(10), [0.0, 0.03, -0.43]),
        ("lfoot_g", Some(11), [0.0, -0.03, -0.42]),
        ("rthigh_g", Some(0), [0.1, 0.0, 0.95]),
        ("rshin_g", Some(13), [0.0, 0.03, -0.43]),
        ("rfoot_g", Some(14), [0.0, -0.03, -0.42]),
    ];

    /// A body in a world of its own.
    pub struct Body {
        pub world: World,
        pub limbs: Limbs,
        nodes: Vec<Entity>,
    }

    fn model(nodes: &[(&str, Option<usize>, [f32; 3])]) -> ModelIr {
        let mut model = crate::course::model_of("body", Vec::new());
        model.nodes.clear();
        for &(name, parent, translation) in nodes {
            let above = parent.map_or(IDENTITY, |parent| model.nodes[parent].world);
            let mut world = above;
            for (axis, by) in translation.into_iter().enumerate() {
                world[axis][3] += by;
            }
            model.nodes.push(NodeIr {
                name: name.into(),
                parent,
                translation,
                rotation: [0.0, 0.0, 0.0, 1.0],
                world,
                animated: true,
            });
        }
        model
    }

    impl Body {
        pub fn new() -> Result<Self, String> {
            let model = model(&NODES);
            let mut world = World::new();
            let nodes: Vec<Entity> = (NODES.iter())
                .map(|(_, _, at)| world.spawn(Transform::from_xyz(at[0], at[1], at[2])).id())
                .collect();
            let limbs = Limbs::of(&model, &nodes).ok_or("the body has no limbs")?;
            Ok(Self {
                world,
                limbs,
                nodes,
            })
        }

        /// Runs `with` on the transforms of the body.
        pub fn pose<T>(
            &mut self,
            with: impl FnOnce(&Limbs, &mut Query<&mut Transform>) -> T,
        ) -> Result<T, String> {
            let mut state: SystemState<Query<&mut Transform>> = SystemState::new(&mut self.world);
            let mut transforms = state
                .get_mut(&mut self.world)
                .map_err(|error| format!("{error:?}"))?;
            Ok(with(&self.limbs, &mut transforms))
        }

        /// Moves the whole body by `by`, in the space of the model.
        pub fn shift(&mut self, by: Vec3) {
            if let Some(mut root) = self.world.get_mut::<Transform>(self.nodes[0]) {
                root.translation += by;
            }
        }

        /// Where the node `node` is in the space of the model.
        fn stands(&self, node: usize) -> Transform {
            let own = self.world.get::<Transform>(self.nodes[node]);
            let own = own.copied().unwrap_or(Transform::IDENTITY);
            match NODES[node].1 {
                Some(parent) => self.stands(parent).mul_transform(own),
                None => own,
            }
        }
    }

    fn limb(limbs: &Limbs, side: usize, is_arm: bool) -> Result<&Limb, String> {
        let all = if is_arm { &limbs.hands } else { &limbs.feet };
        all[side].as_ref().ok_or("a limb is missing".into())
    }

    /// Moves a limb of a new body to `wanted`. Returns how far the end is from there, and the body.
    fn moves(
        (side, is_arm): (usize, bool),
        wanted: Vec3,
        share: f32,
    ) -> Result<(f32, Body), String> {
        let mut body = Body::new()?;
        let end = body.pose(|limbs, transforms| {
            let limb = limb(limbs, side, is_arm)?;
            limb.reach(wanted, share, transforms);
            limb.end(transforms).ok_or(String::from("no end"))
        })??;
        Ok((end.distance(wanted), body))
    }

    /// Hands and feet come to places in front of the body, beside it and over it. It is the sole that
    /// comes to the place, and the ankle is over it. The bones keep their lengths, an elbow goes
    /// down or to the back, and a knee goes to the front.
    fn reaches() -> Result<String, String> {
        let hands = [
            [-0.2, 0.4, 1.3],
            [-0.5, 0.1, 1.2],
            [-0.1, 0.3, 1.7],
            [-0.25, 0.25, 1.05],
        ];
        let feet = [[-0.1, 0.3, 0.4], [-0.3, 0.1, 0.2], [-0.15, 0.5, 0.6]];
        let places = (hands.iter().map(|at| (true, *at))).chain(feet.iter().map(|at| (false, *at)));
        let (mut most_off, mut most_longer, mut wrong) = (0.0_f32, 0.0_f32, Vec::new());
        let mut ankles_off = 0.0_f32;
        for (is_arm, [x, y, z]) in places {
            for side in 0..2 {
                let x = if side == 0 { x } else { -x };
                let (off, body) = moves((side, is_arm), Vec3::new(x, y, z), 1.0)?;
                most_off = most_off.max(off);
                let first = [[2, 6], [10, 13]][usize::from(!is_arm)][side];
                let [root, middle, last] =
                    [0, 1, 2].map(|nth| body.stands(first + nth).translation);
                if !is_arm {
                    ankles_off = ankles_off.max((last.z - z - ANKLE_M).abs());
                }
                for (bone, node) in [(middle - root, first + 1), (last - middle, first + 2)] {
                    let long = Vec3::from_array(NODES[node].2).length();
                    most_longer = most_longer.max((bone.length() - long).abs());
                }
                let line = (last - root).normalize_or_zero();
                let side_of_middle = (middle - root).reject_from_normalized(line);
                let is_right = match is_arm {
                    true => side_of_middle.z < 0.0 || side_of_middle.y < 0.0,
                    false => side_of_middle.y > 0.0 || side_of_middle.z > 0.0,
                };
                if !is_right {
                    wrong.push((is_arm, side, side_of_middle));
                }
            }
        }
        check(
            most_off < NEAR_M && ankles_off < NEAR_M && most_longer < NEAR_M && wrong.is_empty(),
            format!(
                "the ends are at most {:.2} mm off, the ankles are at most {:.2} mm from their height over the soles, the bones change by {:.2} mm, and these limbs bend to the wrong side: {wrong:?}",
                most_off * 1_000.0,
                ankles_off * 1_000.0,
                most_longer * 1_000.0
            ),
        )
    }

    /// An arm that is too short points straight at the place.
    fn too_far() -> Result<String, String> {
        let wanted = Vec3::new(-0.2, 3.0, 1.4);
        let (off, body) = moves((0, true), wanted, 1.0)?;
        let [shoulder, elbow] = [2, 3].map(|node| body.stands(node).translation);
        let bend = (elbow - shoulder)
            .angle_between(wanted - elbow)
            .to_degrees();
        check(
            bend < 5.0 && (off - 3.0).abs() < 0.7,
            format!(
                "the arm bends by {bend:.1} degrees, and the palm is {off:.2} m from the place"
            ),
        )
    }

    /// With a share of the way, the hand goes only so far. A foot keeps its turn.
    fn shares() -> Result<String, String> {
        let wanted = Vec3::new(-0.2, 0.4, 1.3);
        let far = [0.0, 0.25, 0.5, 1.0].map(|share| moves((0, true), wanted, share));
        let mut offs = Vec::new();
        for moved in far {
            offs.push(moved?.0);
        }
        let falls = offs.windows(2).all(|pair| pair[1] < pair[0]);
        let is_half = (offs[2] - offs[0] / 2.0).abs() < NEAR_M;
        let (_, body) = moves((1, false), Vec3::new(0.15, 0.5, 0.6), 1.0)?;
        let turned = body.stands(15).rotation.angle_between(Quat::IDENTITY);
        check(
            falls && is_half && offs[3] < NEAR_M && turned.to_degrees() < 0.5,
            format!(
                "the palm is {offs:.3?} m from its place with 0, 25, 50 and 100%. The foot turned by {:.2} degrees",
                turned.to_degrees()
            ),
        )
    }

    /// A model without arms and legs has no limbs, and one with a single arm has only that one.
    fn other_bodies() -> Result<String, String> {
        let mut world = World::new();
        let nodes: Vec<Entity> = NODES.iter().map(|_| world.spawn_empty().id()).collect();
        let none = Limbs::of(&model(&NODES[..2]), &nodes);
        let one = Limbs::of(&model(&NODES[..6]), &nodes);
        let has = |all: &[Option<Limb>; 2]| [all[0].is_some(), all[1].is_some()];
        let one = one.map(|limbs| (has(&limbs.hands), has(&limbs.feet)));
        check(
            none.is_none() && one == Some(([true, false], [false, false])),
            format!("without limbs: {none:?}. With one arm: {one:?}"),
        )
    }

    pub fn probes() -> Checks {
        vec![
            ("hands and feet come to their places", reaches()),
            ("an arm points at a place too far away", too_far()),
            ("a hand goes a share of the way", shares()),
            ("bodies without some limbs", other_bodies()),
        ]
    }
}
