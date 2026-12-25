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

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Mat4;

    /// The bones of the arms at the places of our woman, and one more bone
    /// between the collar and the upper arm.
    fn body() -> Vec<NodeIr> {
        let mut nodes: Vec<NodeIr> = Vec::new();
        let mut add = |name: &str, parent: Option<usize>, place: Vec3, turn: Quat| {
            let above = parent.map_or(Mat4::IDENTITY, |at: usize| to_mat4(&nodes[at].world));
            let world = above * Mat4::from_rotation_translation(turn, place);
            nodes.push(NodeIr {
                name: name.into(),
                parent,
                translation: place.to_array(),
                rotation: turn.to_array(),
                world: world.transpose().to_cols_array_2d(),
                animated: true,
            });
            nodes.len() - 1
        };
        let bent = Quat::from_rotation_x(0.3);
        let chest = add("TorsoUpr_g", None, Vec3::Z * 1.13, bent);
        for (side, x) in [("l", -1.0), ("r", 1.0)] {
            let in_chest = |at: Vec3| bent.inverse() * at;
            let collar = add(
                &format!("{side}collar_g"),
                Some(chest),
                in_chest(Vec3::new(0.03 * x, 0.05, 0.27)),
                bent.inverse(),
            );
            let upper = add(
                &format!("{side}bicep_g"),
                Some(collar),
                Vec3::new(0.13 * x, -0.08, 0.0),
                Quat::IDENTITY,
            );
            let fore = add(
                &format!("{side}forearm_g"),
                Some(upper),
                Vec3::new(0.02 * x, 0.0, -0.25),
                Quat::IDENTITY,
            );
            let hand = Vec3::new(0.05 * x, 0.03, -0.25);
            add(&format!("{side}hand_g"), Some(fore), hand, Quat::IDENTITY);
        }
        nodes
    }

    /// The bones of the arms of our man from the chest down, with their places
    /// and rotations in the space of the bone above. Each arm has two bones
    /// more than the rule names, and the axes of the right arm point other ways
    /// than those of the left one.
    fn man() -> Vec<NodeIr> {
        type Bone = (&'static str, [f32; 3], [f32; 4]);
        const LEFT: [Bone; 6] = [
            (
                "lcollar_dum",
                [-0.0007, 0.0839, 0.1565],
                [0.0, 0.0, 0.0, 1.0],
            ),
            (
                "lcollar_g",
                [-0.0264, 0.0190, 0.0384],
                [-0.0002, 0.5, -0.0001, 0.8660],
            ),
            (
                "lbicep_g",
                [-0.0829, -0.0977, -0.1255],
                [-0.0164, -0.2207, -0.0053, 0.9752],
            ),
            (
                "lbicepl_g",
                [-0.0101, -0.0027, -0.1721],
                [-0.0048, 0.0048, -0.0018, 1.0],
            ),
            (
                "lforearm_g",
                [-0.0036, -0.0004, -0.0738],
                [-0.0474, -0.0528, -0.0012, 0.9975],
            ),
            (
                "lhand_g",
                [-0.0408, 0.0385, -0.2669],
                [0.0162, 0.0084, 0.1635, 0.9864],
            ),
        ];
        const RIGHT: [Bone; 6] = [
            (
                "rcollar_dum",
                [-0.0007, 0.0839, 0.1565],
                [0.0, 0.0, 0.0, 1.0],
            ),
            (
                "rcollar_g",
                [0.0278, 0.0190, 0.0384],
                [0.8658, -0.0107, 0.4999, 0.0191],
            ),
            (
                "rbicep_g",
                [0.0829, 0.0921, 0.1296],
                [0.9724, 0.0013, 0.2335, -0.0005],
            ),
            (
                "rbicepl_g",
                [0.0056, 0.0005, -0.1723],
                [-0.0010, -0.0021, -0.0107, 0.9999],
            ),
            (
                "rforearm_g",
                [0.0021, 0.0004, -0.0738],
                [-0.0436, 0.0392, 0.0017, 0.9983],
            ),
            (
                "rhand_g",
                [0.0491, 0.0421, -0.2650],
                [0.0409, -0.0195, -0.1563, 0.9867],
            ),
        ];
        let mut nodes: Vec<NodeIr> = Vec::new();
        let chest = [("torsoupr_g", [0.0, -0.0416, 1.2085], [0.0, 0.0, 0.0, 1.0])];
        for bones in [&chest[..], &LEFT, &RIGHT] {
            for (at, &(name, place, turn)) in bones.iter().enumerate() {
                let parent = match (nodes.len(), at) {
                    (0, _) => None,
                    (_, 0) => Some(0),
                    (all, _) => Some(all - 1),
                };
                let turn = Quat::from_array(turn).normalize();
                let above = parent.map_or(Mat4::IDENTITY, |up| to_mat4(&nodes[up].world));
                let world = above * Mat4::from_rotation_translation(turn, Vec3::from(place));
                nodes.push(NodeIr {
                    name: name.into(),
                    parent,
                    translation: place,
                    rotation: turn.to_array(),
                    world: world.transpose().to_cols_array_2d(),
                    animated: true,
                });
            }
        }
        nodes
    }

    fn node(nodes: &[NodeIr], name: &str) -> usize {
        (nodes
            .iter()
            .position(|node| node.name.eq_ignore_ascii_case(name)))
        .unwrap()
    }

    fn pose(nodes: &[NodeIr]) -> Vec<(Vec3, Quat)> {
        (nodes.iter())
            .map(|node| {
                (
                    Vec3::from(node.translation),
                    Quat::from_array(node.rotation),
                )
            })
            .collect()
    }

    /// The angle between two rotations in degrees. `Quat::angle_between` is off
    /// by up to 0.06 degrees for small angles.
    fn between(a: Quat, b: Quat) -> f32 {
        (a * b.inverse()).to_scaled_axis().length().to_degrees()
    }

    /// The place and the rotation of each node in the space of the model.
    fn worlds(nodes: &[NodeIr], pose: &[(Vec3, Quat)]) -> Vec<(Vec3, Quat)> {
        let mut worlds: Vec<(Vec3, Quat)> = Vec::new();
        for (node, &(place, turn)) in nodes.iter().zip(pose) {
            let (at, above) = (node.parent).map_or((Vec3::ZERO, Quat::IDENTITY), |up| worlds[up]);
            worlds.push((at + above * place, above * turn));
        }
        worlds
    }

    #[test]
    fn hanging_arms_go_outward_by_the_whole_angle() {
        let nodes = body();
        let rule = ArmsOut::new(&nodes, 4.0).unwrap();
        let mut turned = pose(&nodes);
        rule.apply(Hold::default(), &mut turned);
        let (old, new) = (worlds(&nodes, &pose(&nodes)), worlds(&nodes, &turned));
        for (side, sign) in [("l", -1.0), ("r", 1.0)] {
            let at = |name: &str| node(&nodes, &format!("{side}{name}"));
            assert_eq!(old[at("bicep_g")].0, new[at("bicep_g")].0);
            let turn = (new[at("hand_g")].1 * old[at("hand_g")].1.inverse()).to_scaled_axis();
            // The model faces along Y.
            let wanted = Vec3::Y * -sign * 4.0_f32.to_radians();
            assert!((turn - wanted).length() < 1e-4, "{side}: {turn}");
            let way = (new[at("hand_g")].0 - old[at("hand_g")].0) * sign;
            assert!((0.030..0.040).contains(&way.x), "{side}: {way}");
        }
    }

    #[test]
    fn the_arms_of_a_man_turn_like_those_of_a_woman() {
        for (who, nodes) in [("woman", body()), ("man", man())] {
            let rule = ArmsOut::new(&nodes, 4.0).unwrap();
            // Both arms hang down, 10 degrees away from the body. The elbows are
            // bent as in the model.
            let mut hangs = pose(&nodes);
            for (side, sign) in [("l", -1.0), ("r", 1.0)] {
                let at = |name: &str| node(&nodes, &format!("{side}{name}"));
                let now = worlds(&nodes, &hangs);
                let (upper, above) = (at("bicep_g"), nodes[at("bicep_g")].parent.unwrap());
                let way = (now[at("forearm_g")].0 - now[upper].0).normalize();
                let down = Quat::from_rotation_y(-sign * 10.0_f32.to_radians()) * Vec3::NEG_Z;
                let lowers = Quat::from_rotation_arc(way, down);
                hangs[upper].1 = now[above].1.inverse() * lowers * now[upper].1;
            }
            let mut turned = hangs.clone();
            rule.apply(Hold::default(), &mut turned);
            let (old, new) = (worlds(&nodes, &hangs), worlds(&nodes, &turned));
            for (side, sign) in [("l", -1.0), ("r", 1.0)] {
                let at = |name: &str| node(&nodes, &format!("{side}{name}"));
                let shoulder = old[at("bicep_g")].0;
                let turn = Quat::from_rotation_y(-sign * 4.0_f32.to_radians());
                for bone in ["bicep_g", "forearm_g", "hand_g"].map(at) {
                    let name = &nodes[bone].name;
                    let place = shoulder + turn * (old[bone].0 - shoulder);
                    let off = new[bone].0.distance(place);
                    assert!(off < 1e-5, "{who}, {name}: {off} m");
                    let way = between(new[bone].1, turn * old[bone].1);
                    assert!(way < 0.01, "{who}, {name}: {way} degrees");
                }
                let hand = at("hand_g");
                let out = (new[hand].0.x - old[hand].0.x) * sign;
                assert!((0.025..0.045).contains(&out), "{who}, {side}: {out} m");
            }
        }
    }

    #[test]
    fn a_hand_that_keeps_its_way_only_moves() {
        let nodes = body();
        let rule = ArmsOut::new(&nodes, 4.0).unwrap();
        let hold = Hold {
            free: [1.0, 0.0],
            keeps_way: [1.0; 2],
        };
        let mut turned = pose(&nodes);
        rule.apply(hold, &mut turned);
        let (old, new) = (worlds(&nodes, &pose(&nodes)), worlds(&nodes, &turned));
        let [left, right] = ["lhand_g", "rhand_g"].map(|name| node(&nodes, name));
        assert!(between(old[left].1, new[left].1) < 1e-3);
        assert!(old[left].0.distance(new[left].0) > 0.03);
        assert!(old[right].0.distance(new[right].0) < 1e-6);
    }

    #[test]
    fn raised_arms_and_close_hands_stay() {
        let nodes = body();
        let rule = ArmsOut::new(&nodes, 4.0).unwrap();
        let [left, right] = ["lbicep_g", "rbicep_g"].map(|name| node(&nodes, name));
        let moved = |pose: &[(Vec3, Quat)]| {
            let mut turned = pose.to_vec();
            rule.apply(Hold::default(), &mut turned);
            [left, right].map(|at| between(turned[at].1, pose[at].1))
        };
        let mut raised = pose(&nodes);
        raised[left].1 = Quat::from_rotation_x(70.0_f32.to_radians());
        let [still, turns] = moved(&raised);
        assert!(
            still < 0.05 && (turns - 4.0).abs() < 0.05,
            "{still} {turns}"
        );
        let mut close = pose(&nodes);
        for (at, side) in [("lforearm_g", 1.0), ("rforearm_g", -1.0)] {
            let at = node(&nodes, at);
            close[at].1 = Quat::from_rotation_z(side * -1.0) * Quat::from_rotation_x(1.6);
        }
        let hands = worlds(&nodes, &close);
        let [a, b] = ["lhand_g", "rhand_g"].map(|name| hands[node(&nodes, name)].0);
        assert!(a.distance(b) < HANDS_ON_ONE_M, "{}", a.distance(b));
        assert!(moved(&close).iter().all(|turn| *turn < 0.05));
    }

    #[test]
    fn the_turn_never_jumps() {
        let nodes = body();
        let rule = ArmsOut::new(&nodes, 4.0).unwrap();
        let left = node(&nodes, "lbicep_g");
        let mut last: Option<f32> = None;
        for step in 0..=1800 {
            let mut now = pose(&nodes);
            now[left].1 = Quat::from_rotation_x((step as f32 * 0.1).to_radians());
            let before = now[left].1;
            rule.apply(Hold::default(), &mut now);
            let turn = between(now[left].1, before);
            // The arm moves by 0.1 degrees in each step.
            assert!(
                last.is_none_or(|last| (turn - last).abs() < 0.04),
                "{step}: {turn}"
            );
            last = Some(turn);
        }
    }

    #[test]
    fn no_number_means_no_turn() {
        let nodes = body();
        assert!(ArmsOut::new(&nodes, 0.0).is_none());
        assert!(ArmsOut::new(&nodes, f32::NAN).is_none());
        assert!(ArmsOut::new(&[], 4.0).is_none());
    }
}
