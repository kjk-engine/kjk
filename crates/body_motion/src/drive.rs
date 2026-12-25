//! Moves the bones that no clip knows.
//!
//! The new bodies have extra bones that keep their limbs in shape. Some take
//! a part of the twist along an arm or a leg, some take half of the bend of a
//! joint, and one for each finger bends its last joint. The exporter
//! (`tools/mpfb_mannequin/joint_skin.py`) fits the skin to them, and both
//! files must work the same way.

use glam::{Quat, Vec3};

use body_fit::Wound;

use crate::finger::last_joint;
use crate::pose::{Joint, Pose, Skeleton};

/// Two bones of a joint, with all that hangs on it.
#[derive(Debug, Clone)]
struct Arm {
    collar: Turned,
    upper: Turned,
    fore: Turned,
    hand: Turned,
    /// The joints of the shoulder, the elbow and the wrist.
    at: [usize; 3],
    /// Along the upper arm and the forearm, in the pose of the mesh.
    axis: [Vec3; 2],
    shoulder: usize,
    /// From the one without the upper arm's twist on, each with more of it.
    uppers: Vec<usize>,
    elbow: usize,
    fores: [usize; 4],
    wrist: usize,
    /// The middle bone and the last one of each finger.
    fingers: Vec<[usize; 2]>,
}

#[derive(Debug, Clone)]
struct Leg {
    pelvis: Turned,
    thigh: Turned,
    shin: Turned,
    foot: Turned,
    axis: [Vec3; 2],
    hip: usize,
    thighs: [usize; 2],
    knee: usize,
    shin_low: usize,
}

/// A bone whose turn away from the pose of the mesh is wanted: the node, and
/// what takes that node's turn there.
#[derive(Debug, Clone, Copy)]
struct Turned {
    node: usize,
    rest: Quat,
}

impl Turned {
    fn of(self, pose: &Pose) -> Quat {
        self.by(&|node| pose.global[node].turn)
    }

    fn by(self, turn: &dyn Fn(usize) -> Quat) -> Quat {
        turn(self.node) * self.rest
    }
}

/// An elbow as the hinge that it is.
#[derive(Debug, Clone)]
pub struct Elbow {
    pub upper: usize,
    pub fore: usize,
    turned: [Turned; 2],
    axis: [Vec3; 2],
    /// Straight ahead of the body and across the upper arm, in the pose of
    /// the mesh.
    front: Vec3,
}

impl Elbow {
    /// Which way the forearm bends, as an angle round the upper arm from
    /// straight ahead, and how far it bends (radians).
    pub fn bend(&self, pose: &Pose) -> (f32, f32) {
        let [upper, fore] = self.turned.map(|bone| bone.of(pose));
        let way = upper.inverse() * fore * self.axis[1];
        let axis = self.axis[0];
        let across = way - axis * way.dot(axis);
        let round = across
            .dot(axis.cross(self.front))
            .atan2(across.dot(self.front));
        (round, across.length().atan2(way.dot(axis)))
    }
}

/// The driven bones of a body.
#[derive(Debug, Clone)]
pub struct Drive {
    arms: Vec<Arm>,
    legs: Vec<Leg>,
}

/// The most that an arm is wound up (radians).
const WOUND: f32 = 3.5;

/// Splits a turn into a twist about `axis` (radians) and the bend that comes
/// after it.
pub fn split(turn: Quat, axis: Vec3) -> (Quat, f32) {
    let along = Vec3::new(turn.x, turn.y, turn.z).dot(axis);
    let mut twist = 2.0 * along.atan2(turn.w);
    if twist > std::f32::consts::PI {
        twist -= std::f32::consts::TAU;
    } else if twist < -std::f32::consts::PI {
        twist += std::f32::consts::TAU;
    }
    (
        (turn * Quat::from_axis_angle(axis, -twist)).normalize(),
        twist,
    )
}

/// The angle `twist` as less than half a turn either way (radians).
pub fn around(twist: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    (twist + PI).rem_euclid(TAU) - PI
}

/// The way round that a twist is spread along an arm. An arm that a clip turns
/// by more than half a turn goes on the same way, because its skin would jump
/// to the other way round in one moment. Past `WOUND` it does.
fn wind(was: &mut f32, twist: f32) -> f32 {
    let on = *was + around(twist - *was);
    *was = if on.abs() > WOUND { around(on) } else { on };
    *was
}

fn part(turn: Quat, share: f32) -> Quat {
    let turn = if turn.w < 0.0 { -turn } else { turn };
    Quat::IDENTITY.slerp(turn, share)
}

impl Drive {
    /// `None` for a body without driven bones.
    pub fn of(skeleton: &Skeleton) -> Option<Drive> {
        let rest = &skeleton.rest_global;
        let plain = |node: usize| Turned {
            node,
            rest: rest[node].turn.inverse(),
        };
        // A pose node already has the turn away from the mesh.
        let marked = |node: usize| Turned {
            node,
            rest: Quat::IDENTITY,
        };
        let arm = |s: char| -> Option<Arm> {
            let named = |name: &str| skeleton.joint(&format!("{s}{name}"));
            let at = [named("bicep_g")?, named("forearm_g")?, named("hand_g")?];
            let (upper, fore) = (marked(named("hlp_meshu_g")?), marked(named("hlp_meshf_g")?));
            let along = |from: usize, to: usize, bone: Turned| {
                (rest[bone.node].turn.inverse() * (rest[to].at - rest[from].at))
                    .normalize_or(Vec3::Z)
            };
            let fingers = ["thumb", "afngr", "bfngr", "cfngr", "dfngr"];
            Some(Arm {
                collar: plain(named("collar_g")?),
                hand: marked(named("hlp_meshh_g")?),
                axis: [along(at[0], at[1], upper), along(at[1], at[2], fore)],
                upper,
                fore,
                at,
                shoulder: named("hlp_shoulder_g")?,
                uppers: [named("hlp_upper0_g")?, named("hlp_upper1_g")?]
                    .into_iter()
                    .chain(named("hlp_upper2_g"))
                    .collect(),
                elbow: named("hlp_elbow_g")?,
                fores: [
                    named("hlp_fore0_g")?,
                    named("hlp_fore1_g")?,
                    named("hlp_fore2_g")?,
                    named("hlp_fore3_g")?,
                ],
                wrist: named("hlp_wrist_g")?,
                fingers: (fingers.iter().enumerate())
                    .map(|(i, f)| {
                        Some([
                            named(&format!("{f}t_g"))?,
                            named(&format!("hlp_finger{i}_g"))?,
                        ])
                    })
                    .collect::<Option<_>>()?,
            })
        };
        let leg = |s: char| -> Option<Leg> {
            let named = |name: &str| skeleton.joint(&format!("{s}{name}"));
            let (thigh, shin, foot) = (named("thigh_g")?, named("shin_g")?, named("foot_g")?);
            let along =
                |from: usize, to: usize| (rest[to].at - rest[from].at).normalize_or(Vec3::NEG_Z);
            Some(Leg {
                pelvis: plain(skeleton.joint("pelvis_g")?),
                thigh: plain(thigh),
                shin: plain(shin),
                foot: plain(foot),
                axis: [along(thigh, shin), along(shin, foot)],
                hip: named("hlp_hip_g")?,
                thighs: [named("hlp_thigh0_g")?, named("hlp_thigh1_g")?],
                knee: named("hlp_knee_g")?,
                shin_low: named("hlp_shin1_g")?,
            })
        };
        Some(Drive {
            arms: vec![arm('l')?, arm('r')?],
            legs: vec![leg('l')?, leg('r')?],
        })
    }

    /// How far each forearm twists away from its upper arm, and each hand
    /// from its forearm (radians), in a body whose nodes have the turns
    /// `turn`.
    pub fn twists(&self, turn: &dyn Fn(usize) -> Quat) -> Vec<[f32; 2]> {
        (self.arms.iter())
            .map(|arm| {
                let [upper, fore, hand] = [arm.upper, arm.fore, arm.hand].map(|bone| bone.by(turn));
                let twist = |a: Quat, b: Quat| split(a.inverse() * b, arm.axis[1]).1;
                [twist(upper, fore), twist(fore, hand)]
            })
            .collect()
    }

    /// How far the forearm of `side` (0 is left) twists from the elbow to the
    /// hand when the hand turns by `turned` under itself (radians).
    pub fn wrung(&self, side: usize, pose: &Pose, turned: Quat) -> f32 {
        let arm = &self.arms[side];
        let [upper, fore, hand] = [arm.upper, arm.fore, arm.hand].map(|bone| bone.of(pose));
        let whole = pose.global[arm.at[2]].turn;
        let hand = whole * turned * whole.inverse() * hand;
        let twist = |a: Quat, b: Quat| split(a.inverse() * b, arm.axis[1]).1;
        around(twist(upper, fore) + twist(fore, hand)).abs()
    }

    /// Both elbows, left and right.
    pub fn elbows(&self) -> Vec<Elbow> {
        (self.arms.iter())
            .map(|arm| {
                let front = (Vec3::Y - arm.axis[0] * arm.axis[0].y).normalize_or(Vec3::X);
                Elbow {
                    upper: arm.at[0],
                    fore: arm.at[1],
                    turned: [arm.upper, arm.fore],
                    axis: arm.axis,
                    front,
                }
            })
            .collect()
    }

    /// Places every driven bone. The others must have their places.
    pub fn drive(&self, pose: &mut Pose) {
        self.drive_on(pose, &mut Wound::default());
    }

    /// Places them as they come from the pose before, whose twists are `wound`.
    pub fn drive_on(&self, pose: &mut Pose, wound: &mut Wound) {
        for (arm, wound) in self.arms.iter().zip(&mut wound.0) {
            let [shoulder, elbow, wrist] = arm.at.map(|joint| pose.global[joint].at);
            let (collar, upper, fore) =
                (arm.collar.of(pose), arm.upper.of(pose), arm.fore.of(pose));
            let (bend, twist) = split(collar.inverse() * upper, arm.axis[0]);
            let twist = wind(&mut wound[0], twist);
            place(pose, arm.shoulder, shoulder, collar * part(bend, 0.5));
            for (i, &bone) in arm.uppers.iter().enumerate() {
                let share = i as f32 / arm.uppers.len() as f32;
                place(
                    pose,
                    bone,
                    shoulder,
                    collar * bend * Quat::from_axis_angle(arm.axis[0], share * twist),
                );
            }
            let (bend, at_elbow) = split(upper.inverse() * fore, arm.axis[1]);
            place(pose, arm.elbow, elbow, upper * part(bend, 0.5));
            let hand = arm.hand.of(pose);
            let (_, at_wrist) = split(fore.inverse() * hand, arm.axis[1]);
            // Both together may be more than half a turn, and the short way
            // round is the one that skin takes.
            let whole = wind(&mut wound[1], at_elbow + at_wrist);
            let twisted =
                |share: f32| upper * bend * Quat::from_axis_angle(arm.axis[1], share * whole);
            for (i, bone) in arm.fores.into_iter().enumerate() {
                place(pose, bone, elbow, twisted(i as f32 / 3.0));
            }
            let low = twisted(1.0);
            place(
                pose,
                arm.wrist,
                wrist,
                low * part(low.inverse() * hand, 0.5),
            );
            for [middle, last] in &arm.fingers {
                pose.local[*last] = last_joint(
                    pose.rest(*last),
                    pose.rest(*middle),
                    pose.local[*middle].turn,
                );
                pose.global[*last] = pose.global[*middle].then(pose.local[*last]);
            }
        }
        for leg in &self.legs {
            let [hip, knee] = [leg.thigh.node, leg.shin.node].map(|joint| pose.global[joint].at);
            let (pelvis, thigh) = (leg.pelvis.of(pose), leg.thigh.of(pose));
            let (shin, foot) = (leg.shin.of(pose), leg.foot.of(pose));
            let (bend, twist) = split(pelvis.inverse() * thigh, leg.axis[0]);
            place(pose, leg.hip, hip, pelvis * part(bend, 0.5));
            place(pose, leg.thighs[0], hip, pelvis * bend);
            let half = Quat::from_axis_angle(leg.axis[0], 0.5 * twist);
            place(pose, leg.thighs[1], hip, pelvis * bend * half);
            place(
                pose,
                leg.knee,
                knee,
                thigh * part(thigh.inverse() * shin, 0.5),
            );
            let (_, twist) = split(shin.inverse() * foot, leg.axis[1]);
            place(
                pose,
                leg.shin_low,
                knee,
                shin * Quat::from_axis_angle(leg.axis[1], twist),
            );
        }
    }
}

/// Puts a bone at `at` with the turn `turn`, both in the model's space.
fn place(pose: &mut Pose, bone: usize, at: Vec3, turn: Quat) {
    pose.put(
        bone,
        Joint {
            at,
            turn: turn.normalize(),
        },
    );
}
