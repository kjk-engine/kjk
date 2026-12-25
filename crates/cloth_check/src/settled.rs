//! The poses of a clip as the game draws them.
//!
//! The game corrects each pose after a clip has moved the bones (`body_motion`). The feet
//! stand on the floor, the arms stay out of the body, and the bones that no clip moves follow
//! the others. A correction depends on the poses before it, so it has no answer for one time
//! alone. `Settled` therefore plays a clip once, in steps of 1/60 second, and keeps the poses.
//! All frame rates see the same movement in this way.
//!
//! The floor is level and the hands are empty, as in `tools/equipment/check.py`. The test draws
//! a lightsaber at the node of the right hand all the same. In the game, the left hand also
//! takes hold of the hilt in some clips, and the hilt lies a little differently in the hand.

use asset_ja::rig::OwnKey;
use asset_odyssey::anim::AnimationIr;
use asset_odyssey::model::ModelIr;
use body_motion::feet::{Ground, runs_under};
use body_motion::physique::Physique;
use body_motion::pose::{Joint, Pose, locals};
use body_motion::settle::{Hands, Settle, Stand};
use glam::Vec3;
use loose::Frame;
use motion_audit::clips::{self as kind, Kind};

/// The time between two poses, in seconds.
const STEP: f32 = 1.0 / 60.0;

/// How long a clip that loops has been running before its start, at least, in seconds. It has
/// run once before.
const LEAD: f32 = 0.6;

/// What the corrections have to know about a clip.
pub struct Moves {
    kind: Kind,
    /// How much the clip was made for the limbs of the body that wears it (0 to 1).
    own: f32,
    /// What the body of Jedi Academy does at each key of its clip. The list is empty for a clip
    /// of KOTOR.
    keys: Vec<OwnKey>,
}

impl Moves {
    /// A clip of KOTOR.
    pub fn kotor(name: &str) -> Moves {
        Moves {
            kind: kind::kotor(name),
            own: 0.0,
            keys: Vec::new(),
        }
    }

    /// A clip of Jedi Academy.
    pub fn academy(name: &str, keys: Vec<OwnKey>) -> Moves {
        Moves {
            kind: kind::jedi_academy(name, false),
            own: 1.0,
            keys,
        }
    }

    /// What the body of Jedi Academy does at `time`, between two keys.
    fn key(&self, time: f32) -> Option<OwnKey> {
        let next = (self.keys.partition_point(|key| key.time < time))
            .min(self.keys.len().saturating_sub(1));
        let (a, b) = (self.keys.get(next.saturating_sub(1))?, self.keys.get(next)?);
        let part = ((time - a.time) / (b.time - a.time).max(1e-6)).clamp(0.0, 1.0);
        let mix = |a: f32, b: f32| a + (b - a) * part;
        let mut key = *a;
        key.time = time;
        for (own, next) in (key.soles.iter_mut().flatten()).zip(b.soles.iter().flatten()) {
            *own = own.lerp(*next, part);
        }
        key.second = a.second.zip(b.second).map(|(a, b)| mix(a, b));
        key.fingers = a.fingers.zip(b.fingers).map(|(mut a, b)| {
            let joints = a.iter_mut().flatten().flatten();
            for (own, next) in joints.zip(b.iter().flatten().flatten()) {
                *own = mix(*own, *next);
            }
            a
        });
        Some(key)
    }
}

/// The corrected poses of a clip. Each node is in its parent's space.
pub struct Settled {
    /// One pose for each step, and one more for the end of the clip.
    poses: Vec<Vec<Frame>>,
    length: f32,
}

impl Settled {
    /// Plays `clip` on the body with this `physique`.
    pub fn new(body: &ModelIr, physique: &Physique, clip: &AnimationIr, moves: &Moves) -> Settled {
        let bound = clip.bind(body);
        let at = |time: f32| locals(body, clip, &bound, time);
        let whole = (clip.length / STEP + 1e-3).floor() as usize + 1;
        let way = if moves.kind.gait {
            let poses: Vec<Vec<Joint>> = (0..whole).map(|k| at(k as f32 * STEP)).collect();
            runs_under(physique, &poses, STEP)
        } else {
            Vec3::ZERO
        };
        let own = moves.own;
        let mut settle = Settle::default();
        let mut one = |time: f32, step: f32| {
            let mut pose = Pose::new(&physique.skeleton, at(time));
            let key = moves.key(time);
            let stand = Stand {
                step,
                ground: Ground::runs(way * step),
                share: if moves.kind.air { 0.0 } else { 1.0 },
                own,
                soles: key.map(|key| key.soles),
            };
            let hands = Hands {
                own,
                both: key.and_then(|key| key.second),
                fingers: key.and_then(|key| key.fingers),
                ..Hands::default()
            };
            settle.settle(physique, &mut pose, stand, hands);
            (body.nodes.iter().zip(&pose.global))
                .map(|(node, own)| {
                    let above = node
                        .parent
                        .map_or(Joint::IDENTITY, |parent| pose.global[parent]);
                    let local = above.inverse().then(*own);
                    Frame::new(local.at, local.turn)
                })
                .collect::<Vec<_>>()
        };
        if moves.kind.looped && whole > 2 {
            let lead = ((LEAD / STEP) as usize).clamp(whole - 1, 4 * whole);
            for k in (1..=lead).rev() {
                one((whole - 2 - (k - 1) % (whole - 1)) as f32 * STEP, STEP);
            }
        }
        let mut poses: Vec<_> = (0..whole).map(|k| one(k as f32 * STEP, STEP)).collect();
        let over = clip.length - (whole - 1) as f32 * STEP;
        if over > 1e-4 {
            poses.push(one(clip.length, over));
        }
        Settled {
            poses,
            length: clip.length,
        }
    }

    /// The pose at `time`, between two of the poses.
    pub fn at(&self, time: f32) -> Vec<Frame> {
        let last = self.poses.len() - 1;
        let cell = ((time / STEP).max(0.0) as usize).min(last.saturating_sub(1));
        let from = cell as f32 * STEP;
        let to = (from + STEP).min(self.length).max(from + 1e-4);
        let part = ((time - from) / (to - from)).clamp(0.0, 1.0);
        (self.poses[cell]
            .iter()
            .zip(&self.poses[(cell + 1).min(last)]))
        .map(|(a, b)| {
            Frame::new(
                a.translation.lerp(b.translation, part),
                a.rotation.slerp(b.rotation, part),
            )
        })
        .collect()
    }
}
