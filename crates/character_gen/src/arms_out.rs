//! Thick clothes push the arms away from the body.
//!
//! The clips of the games are made for thin clothes. In a thick robe or an
//! armor, the forearms, hands and sleeves go through the belt and the hip in
//! calm movements. An outfit can therefore say by how many degrees the upper
//! arms are turned outward while it is worn (`arms_out` in its file).
//!
//! `ArmsOut::turns` works on a finished pose, after the clips are mixed and
//! before the helper joints follow the bones. It turns each upper arm about
//! the front axis of the chest, and everything below the upper arm goes with
//! it. The result depends on nothing but the pose and on what the caller
//! says about the arms (`Hold`), so it is the same at every frame rate.
//!
//! - The turn is whole while the upper arm hangs down, and it goes away as
//!   the arm is raised (`HANGS_DEG`, `RAISED_DEG`).
//! - It goes away as the hands come together (`HANDS_ON_ONE_M`,
//!   `HANDS_APART_M`), so that the second hand stays on a weapon that both
//!   hands hold.
//!
//! `tools/equipment/arms_out.py` does the same for the tools that make and
//! test the outfits.

use asset_odyssey::hooks::UPPER_TORSO;
use asset_odyssey::model::NodeIr;
use glam::{Quat, Vec3};

use crate::dressing::to_mat4;

/// The turn is whole while the upper arm is at most this far from the way
/// that points down along the chest, in degrees. In a walk it is at most 27
/// degrees away.
pub const HANGS_DEG: f32 = 30.0;
/// From here on there is no turn.
pub const RAISED_DEG: f32 = 60.0;
/// There is no turn while the wrists are at most this far apart, in metres.
/// Two hands on the hilt of a lightsaber are 0.11 to 0.20 m apart, and two
/// hands on a rifle 0.23 to 0.33 m.
pub const HANDS_ON_ONE_M: f32 = 0.33;
/// The turn is whole from here on. In the clips for walking and standing the
/// wrists are never less than 0.45 m apart.
pub const HANDS_APART_M: f32 = 0.45;

/// The upper arm, the forearm and the hand of the left side and of the right
/// side. The left arm turns the other way round than the right one.
const ARMS: [([&str; 3], f32); 2] = [
    (["lbicep_g", "lforearm_g", "lhand_g"], 1.0),
    (["rbicep_g", "rforearm_g", "rhand_g"], -1.0),
];

/// What the arms of a body are doing. The left arm comes first.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hold {
    /// The share of the turn that each arm gets, from 0 to 1. It is 0 for an
    /// arm whose hand something else has put in its place, such as a hand
    /// that aims a gun.
    pub free: [f32; 2],
    /// How far each hand keeps its direction, from 0 to 1. At 0 it turns
    /// with the arm. At 1 only its place changes, so a blade in the hand
    /// points where it did before.
    pub keeps_way: [f32; 2],
}

impl Default for Hold {
    /// Both arms are free, and the hands hold nothing.
    fn default() -> Self {
        Self {
            free: [1.0; 2],
            keeps_way: [0.0; 2],
        }
    }
}

/// The bones from the chest down to one hand, as numbers of nodes. Each bone
/// hangs on the one before it, and the first one hangs on the chest.
#[derive(Debug, Clone, PartialEq)]
struct Arm {
    chain: Vec<usize>,
    /// The places of the upper arm and of the forearm in `chain`. The hand is
    /// the last one.
    upper: usize,
    fore: usize,
    side: f32,
}

/// The turn of the upper arms on one body.
#[derive(Debug, Clone, PartialEq)]
pub struct ArmsOut {
    degrees: f32,
    /// The front axis of the body and the way down, in the space of the chest.
    front: Vec3,
    down: Vec3,
    arms: [Arm; 2],
}

/// For each bone of `Arm::chain`, its place and its rotation in the space of
/// the chest.
type Placed = Vec<(Vec3, Quat)>;

impl ArmsOut {
    /// For a body with the bones `nodes` in outfits that ask for `degrees`.
    /// None when they ask for no turn, or when the body has other bones than a
    /// person.
    pub fn new(nodes: &[NodeIr], degrees: f32) -> Option<Self> {
        if !(degrees.is_finite() && degrees != 0.0) {
            return None;
        }
        let find =
            |name: &str| (nodes.iter()).position(|node| node.name.eq_ignore_ascii_case(name));
        let chest = find(UPPER_TORSO)?;
        let (_, rest, _) = to_mat4(&nodes[chest].world).to_scale_rotation_translation();
        let arm = |([upper, fore, hand], side): ([&str; 3], f32)| {
            let mut chain = vec![find(hand)?];
            loop {
                let above = nodes[*chain.last()?].parent?;
                if above == chest {
                    break;
                }
                chain.push(above);
            }
            chain.reverse();
            let in_chain = |name| chain.iter().position(|node| Some(*node) == find(name));
            Some(Arm {
                upper: in_chain(upper)?,
                fore: in_chain(fore)?,
                chain,
                side,
            })
        };
        let [left, right] = ARMS.map(arm);
        Some(Self {
            degrees,
            front: rest.inverse() * Vec3::Y,
            down: rest.inverse() * Vec3::NEG_Z,
            arms: [left?, right?],
        })
    }

    /// The nodes that `turns` reads and writes.
    pub fn nodes(&self) -> impl Iterator<Item = usize> + '_ {
        self.arms.iter().flat_map(|arm| arm.chain.iter().copied())
    }

    /// The new rotations of the upper arms and of the hands, each in the space
    /// of the bone above it: first the left upper arm and the left hand, then
    /// the right ones. `local` gives the place and the rotation of a node in
    /// the space of the node above it. None when a node has no place.
    pub fn turns(
        &self,
        hold: Hold,
        local: impl Fn(usize) -> Option<(Vec3, Quat)>,
    ) -> Option<[(usize, Quat); 4]> {
        let placed = |arm: &Arm| -> Option<Placed> {
            let mut bones = Placed::with_capacity(arm.chain.len());
            for &node in &arm.chain {
                let (place, turn) = local(node)?;
                bones.push(match bones.last() {
                    Some(&(at, above)) => (at + above * place, (above * turn).normalize()),
                    None => (place, turn),
                });
            }
            Some(bones)
        };
        let [left, right] = &self.arms;
        let both = [placed(left)?, placed(right)?];
        let [left_hand, right_hand] = both.each_ref().map(|bones| bones[bones.len() - 1].0);
        let apart = share(
            left_hand.distance(right_hand),
            (HANDS_ON_ONE_M, HANDS_APART_M),
        );
        let turned = |number: usize| -> Option<[(usize, Quat); 2]> {
            let (arm, own) = (&self.arms[number], &both[number]);
            let (shoulder, upper) = own[arm.upper];
            let elbow = own[arm.fore].0;
            // The hand hangs on the forearm, perhaps with bones between them.
            // All of them go with the arm.
            let [.., (_, last), (_, hand)] = own[..] else {
                return None;
            };
            let way = elbow - shoulder;
            let raised = (way.cross(self.down).length()).atan2(way.dot(self.down));
            let hangs = 1.0 - share(raised.to_degrees(), (HANGS_DEG, RAISED_DEG));
            let angle = self.degrees * hangs * apart * hold.free[number].clamp(0.0, 1.0);
            let turn = |share: f32| {
                Quat::from_axis_angle(self.front, (angle * share).to_radians() * arm.side)
            };
            let above = match arm.upper {
                0 => Quat::IDENTITY,
                at => own[at - 1].1,
            };
            let keeps = hold.keeps_way[number].clamp(0.0, 1.0);
            Some([
                (
                    arm.chain[arm.upper],
                    (above.inverse() * turn(1.0) * upper).normalize(),
                ),
                (
                    *arm.chain.last()?,
                    ((turn(1.0) * last).inverse() * turn(1.0 - keeps) * hand).normalize(),
                ),
            ])
        };
        let [a, b] = turned(0)?;
        let [c, d] = turned(1)?;
        Some([a, b, c, d])
    }

    /// Turns the arms in `pose`, the place and the rotation of every node in
    /// the space of the node above it.
    pub fn apply(&self, hold: Hold, pose: &mut [(Vec3, Quat)]) {
        if let Some(turns) = self.turns(hold, |node| pose.get(node).copied()) {
            for (node, turn) in turns {
                pose[node].1 = turn;
            }
        }
    }
}

/// How far `x` is on its way from the first to the second of `ends`, from 0
/// to 1, with a soft start and a soft end.
fn share(x: f32, (from, to): (f32, f32)) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
