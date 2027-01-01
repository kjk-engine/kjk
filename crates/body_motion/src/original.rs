//! Where a clip has the left hand against the right hand's weapon on the body
//! that it was made for. The new bodies have other arms, so on them the same
//! turns bring the hands to other places.

use asset_odyssey::model::ModelIr;
use glam::Vec3;

use crate::physique::Physique;
use crate::pose::{Joint, Pose, Skeleton};

/// The joints of an arm from the first one that the other arm does not share
/// to its weapon node, without the letter of its side.
const JOINTS: [&str; 7] = [
    "collar_dum",
    "collar_g",
    "bicep_g",
    "bicepl_g",
    "forearm_g",
    "hand_g",
    "hand",
];

/// Their places under their parents on KOTOR's own bodies, for the left and
/// the right arm (metres). All women share theirs, and so do all men.
type Places = [[[f32; 3]; 7]; 2];
const WOMAN: Places = [
    [
        [-0.0007, 0.0455, 0.1331],
        [-0.0726, -0.0582, 0.1111],
        [0.0168, 0.0145, -0.1112],
        [0.0056, -0.0130, -0.1851],
        [-0.0032, 0.0072, -0.0783],
        [-0.0381, 0.0358, -0.2380],
        [0.0243, 0.0000, -0.0510],
    ],
    [
        [-0.0007, 0.0455, 0.1331],
        [0.0776, -0.0582, 0.1111],
        [-0.0098, -0.0146, 0.1158],
        [-0.0103, 0.0000, -0.1797],
        [-0.0087, -0.0021, -0.0767],
        [0.0355, 0.0196, -0.2295],
        [-0.0196, 0.0020, -0.0819],
    ],
];
const MAN: Places = [
    [
        [-0.0007, 0.0839, 0.1565],
        [-0.0034, -0.0242, 0.0850],
        [-0.0601, -0.0195, -0.1507],
        [-0.0114, 0.0072, -0.2159],
        [-0.0052, -0.0110, -0.0826],
        [-0.0384, 0.0362, -0.2507],
        [0.0373, -0.0049, -0.0747],
    ],
    [
        [-0.0007, 0.0839, 0.1565],
        [0.0032, -0.0224, 0.0874],
        [0.0695, 0.0193, 0.1610],
        [-0.0010, -0.0076, -0.2123],
        [0.0101, 0.0088, -0.0857],
        [0.0448, 0.0384, -0.2420],
        [-0.0314, -0.0130, -0.0856],
    ],
];

/// The joints of a leg from the hips to the toes. The letter of the side
/// comes before all but the first.
const LEG_JOINTS: [&str; 5] = ["pelvis_g", "thigh_g", "shin_g", "foot_g", "foott_g"];

/// A leg of one of KOTOR's own bodies (metres).
struct LegPlaces {
    /// Each joint's place under the one before it, and the hips' under the
    /// root.
    joints: [[f32; 3]; 5],
    /// The edge of the sole's back half in the foot's space, and of its front
    /// half in the toes'.
    heel: &'static [[f32; 3]],
    toes: &'static [[f32; 3]],
}

/// The left leg and the right one.
type Legs = [LegPlaces; 2];
const WOMAN_LEGS: Legs = [
    LegPlaces {
        joints: [
            [0.0032, -0.0216, -0.0103],
            [-0.1071, 0.0077, -0.1331],
            [-0.0039, -0.0207, -0.4169],
            [-0.0013, -0.0194, -0.4066],
            [0.0000, 0.0847, -0.0657],
        ],
        heel: &[
            [0.0736, -0.0252, -0.1019],
            [0.0652, 0.0368, -0.1006],
            [-0.0316, 0.0817, -0.1018],
            [0.0070, -0.0707, -0.1050],
            [0.0590, -0.0623, -0.1032],
        ],
        toes: &[
            [0.0737, 0.0050, -0.0327],
            [0.0369, 0.0927, -0.0310],
            [-0.0028, 0.0879, -0.0323],
            [-0.0259, 0.0435, -0.0345],
        ],
    },
    LegPlaces {
        joints: [
            [0.0032, -0.0216, -0.0103],
            [0.1007, 0.0077, -0.1334],
            [0.0020, -0.0228, -0.4283],
            [0.0027, -0.0200, -0.3956],
            [-0.0002, 0.0864, -0.0626],
        ],
        heel: &[
            [0.0067, -0.0105, -0.1029],
            [-0.0728, 0.0445, -0.1014],
            [-0.0800, -0.0176, -0.1009],
            [-0.0646, -0.0545, -0.1010],
            [-0.0125, -0.0619, -0.1021],
        ],
        toes: &[
            [0.0233, 0.0049, -0.0406],
            [-0.0073, 0.0953, -0.0397],
            [-0.0470, 0.0993, -0.0389],
            [-0.0821, 0.0109, -0.0383],
        ],
    },
];
const MAN_LEGS: Legs = [
    LegPlaces {
        joints: [
            [0.0036, -0.0467, 0.0002],
            [-0.1071, 0.0327, -0.1436],
            [-0.0212, -0.0207, -0.4515],
            [0.0022, -0.0537, -0.3931],
            [-0.0000, 0.1194, -0.1113],
        ],
        heel: &[
            [0.0490, 0.0359, -0.1427],
            [0.0418, 0.0843, -0.1290],
            [-0.0511, 0.0465, -0.1428],
            [-0.0207, -0.0287, -0.1436],
            [0.0268, -0.0153, -0.1433],
        ],
        toes: &[
            [0.0516, 0.0205, -0.0302],
            [0.0228, 0.1206, -0.0292],
            [-0.0299, 0.1202, -0.0293],
            [-0.0627, 0.0115, -0.0306],
        ],
    },
    LegPlaces {
        joints: [
            [0.0036, -0.0467, 0.0002],
            [0.1007, 0.0327, -0.1438],
            [0.0259, -0.0228, -0.4522],
            [-0.0014, -0.0527, -0.3922],
            [-0.0002, 0.1194, -0.1113],
        ],
        heel: &[
            [0.0447, 0.0468, -0.1434],
            [-0.0482, 0.0846, -0.1295],
            [-0.0553, 0.0363, -0.1432],
            [-0.0331, -0.0150, -0.1438],
            [0.0144, -0.0284, -0.1441],
        ],
        toes: &[
            [0.0565, 0.0118, -0.0311],
            [0.0238, 0.1205, -0.0298],
            [-0.0289, 0.1209, -0.0297],
            [-0.0578, 0.0208, -0.0307],
        ],
    },
];

/// The arms and legs of the body that KOTOR's clips were made for.
#[derive(Debug, Clone)]
pub struct Original {
    /// Left and right: the joints of the new body, and their places on the
    /// original.
    chains: [[(usize, Vec3); 7]; 2],
    legs: [OldLeg; 2],
}

#[derive(Debug, Clone)]
struct OldLeg {
    joints: [(usize, Vec3); 5],
    /// The points of its sole: which of the joints carries each, and where.
    sole: Vec<(usize, Vec3)>,
}

/// The left hand in the space of the right hand's weapon.
#[derive(Debug, Clone, Copy)]
pub struct Near {
    pub hand: Joint,
    /// The place in its fist that a weapon of its own hangs from.
    pub hook: Vec3,
    /// How much the original body holds the weapon with it (0 to 1), where
    /// that is known.
    pub both: Option<f32>,
}

impl Original {
    /// A new body takes its clips from the model that it names as its
    /// supermodel, which tells whether they are a woman's.
    pub fn of(ir: &ModelIr, skeleton: &Skeleton) -> Option<Original> {
        let above = ir.supermodel.as_deref().unwrap_or("").to_ascii_lowercase();
        let woman =
            above.contains("female") || above.contains("bastila") || above.starts_with("pf");
        let places = if woman { &WOMAN } else { &MAN };
        let chain = |side: usize| -> Option<[(usize, Vec3); 7]> {
            let mut chain = [(0, Vec3::ZERO); 7];
            for (link, (name, at)) in chain.iter_mut().zip(JOINTS.iter().zip(places[side])) {
                *link = (
                    skeleton.joint(&format!("{}{name}", ["l", "r"][side]))?,
                    Vec3::from_array(at),
                );
            }
            Some(chain)
        };
        let legs = if woman { &WOMAN_LEGS } else { &MAN_LEGS };
        let leg = |side: usize| -> Option<OldLeg> {
            let places = &legs[side];
            let mut joints = [(0, Vec3::ZERO); 5];
            for (i, (name, at)) in LEG_JOINTS.iter().zip(places.joints).enumerate() {
                let letter = if i == 0 { "" } else { ["l", "r"][side] };
                joints[i] = (
                    skeleton.joint(&format!("{letter}{name}"))?,
                    Vec3::from_array(at),
                );
            }
            let on = |joint: usize, points: &[[f32; 3]]| -> Vec<(usize, Vec3)> {
                points
                    .iter()
                    .map(|&p| (joint, Vec3::from_array(p)))
                    .collect()
            };
            Some(OldLeg {
                joints,
                sole: [on(3, places.heel), on(4, places.toes)].concat(),
            })
        };
        Some(Original {
            chains: [chain(0)?, chain(1)?],
            legs: [leg(0)?, leg(1)?],
        })
    }

    /// Where the clip has the joints of a leg of the original body.
    fn frames(&self, side: usize, skeleton: &Skeleton, pose: &Pose) -> [Joint; 5] {
        let joints = self.legs[side].joints;
        let hips = joints[0].0;
        let root = skeleton.parents[hips].map_or(Joint::IDENTITY, |root| pose.global[root]);
        let mut above = root;
        joints.map(|(joint, at)| {
            let local = pose.local[joint];
            // A clip may move the hips under the root.
            let moved = if joint == hips {
                local.at - skeleton.rest[hips].at
            } else {
                Vec3::ZERO
            };
            above = above.then(Joint {
                at: at + moved,
                turn: local.turn,
            });
            above
        })
    }

    /// Where the clip has the soles of the original body, left and right.
    /// `pose` is as the clip has it.
    pub fn soles(&self, skeleton: &Skeleton, pose: &Pose) -> [Vec<Vec3>; 2] {
        [0, 1].map(|side| {
            let frames = self.frames(side, skeleton, pose);
            (self.legs[side].sole.iter())
                .map(|&(joint, at)| frames[joint].point(at))
                .collect()
        })
    }

    /// The same for its knees.
    pub fn knees(&self, skeleton: &Skeleton, pose: &Pose) -> [Vec3; 2] {
        [0, 1].map(|side| self.frames(side, skeleton, pose)[2].at)
    }

    /// Where the clip has the left hand on the original body. `pose` is as
    /// the clip has it.
    fn near(&self, pose: &Pose) -> Near {
        let [left, right] = self.chains.each_ref().map(|chain| {
            let (weapon, line) = chain.split_last().expect("an arm has joints");
            let hand = line.iter().fold(Joint::IDENTITY, |above, &(joint, at)| {
                above.then(Joint {
                    at,
                    turn: pose.local[joint].turn,
                })
            });
            // A clip may move the weapon in the hand.
            (hand, hand.then(pose.local[weapon.0]))
        });
        Near::of(left, right.1)
    }
}

impl Near {
    /// `left` is the left hand and its weapon node, `weapon` the right one.
    fn of(left: (Joint, Joint), weapon: Joint) -> Near {
        let back = weapon.inverse();
        Near {
            hand: back.then(left.0),
            hook: back.point(left.1.at),
            both: None,
        }
    }
}

impl Physique {
    /// Where a pose has the left hand against the right hand's weapon. `own`
    /// is how much the pose was made for this body's own arms (0 to 1).
    pub fn near(&self, pose: &Pose, own: f32) -> Near {
        let [left, right] = &self.arms;
        let here = Near::of(
            (pose.global[left.hand], pose.global[left.weapon]),
            pose.global[right.weapon],
        );
        if own >= 1.0 {
            return here;
        }
        let Some(original) = &self.original else {
            return here;
        };
        let there = original.near(pose);
        if own <= 0.0 {
            return there;
        }
        Near {
            hand: Joint {
                at: there.hand.at.lerp(here.hand.at, own),
                turn: there.hand.turn.slerp(here.hand.turn, own).normalize(),
            },
            hook: there.hook.lerp(here.hook, own),
            both: None,
        }
    }
}
