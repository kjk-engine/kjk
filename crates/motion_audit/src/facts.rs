//! What a clip does on the body that it was made for, where that keeps every
//! other body from a limit. The report names such a cause next to the value.
//! A cause comes only from the original body, never from the new one.

use glam::{Affine3A, Quat, Vec3};

use crate::subject::{JOINTS, Moment};

/// A weapon in the space of the hand that it hangs from.
#[derive(Debug, Clone, Copy)]
pub struct InHand {
    pub at: Vec3,
    /// Two of its own ways. A blade that is only a line has the same twice.
    pub ways: [Vec3; 2],
}

impl InHand {
    pub fn of(hand: &(Vec3, Quat), weapon: &Affine3A) -> InHand {
        let ways = [Vec3::Z, Vec3::X]
            .map(|way| hand.1.inverse() * weapon.transform_vector3(way).normalize_or_zero());
        InHand {
            at: hand.1.inverse() * (Vec3::from(weapon.translation) - hand.0),
            ways,
        }
    }

    pub fn line(hand: &(Vec3, Quat), [from, to]: [Vec3; 2]) -> InHand {
        let way = hand.1.inverse() * (to - from).normalize_or_zero();
        InHand {
            at: hand.1.inverse() * (from - hand.0),
            ways: [way, way],
        }
    }

    fn turned(&self, other: &InHand) -> f32 {
        let angle = |k: usize| self.ways[k].angle_between(other.ways[k]);
        let angle = angle(0).max(angle(1));
        if angle.is_finite() {
            angle.to_degrees()
        } else {
            0.0
        }
    }
}

/// A weapon this far out of the hand (metres) or this far turned in it
/// (degrees) is not held as the hand holds it at other times.
const OUT: f32 = 0.01;
const TURNED: f32 = 25.0;
/// An arm that turns this far in a sixtieth of a second (degrees) jumps from
/// one key of the clip to the next.
const LEAPS: f32 = 30.0;
/// A real wrist twists about 80 degrees either way.
const TWISTED: f32 = 100.0;
/// A real hand turns about 150 degrees against the upper arm, from palm up to
/// palm down.
const WRUNG: f32 = 150.0;
/// A shoulder turns an upper arm by about 90 degrees each way about its own
/// length. A clip that turns it by more than this wrings its skin.
const SHOULDER: f32 = 120.0;
/// A foot turns by about this much each way under its shin (degrees).
const ANKLE: f32 = 40.0;
/// An elbow is a hinge that bends forward. A clip that bends it this far to
/// the side (degrees) wrings the skin above and below it. An arm that is bent
/// less than the second has no way that it bends.
const SIDEWAYS: (f32, f32) = (60.0, 20.0);
/// How long before and after a moment its cause may be (seconds).
const NEAR_S: f32 = 0.1;
/// A foot that turns this far while it stands (degrees) slides at its heel or
/// at its toes.
const PIVOT: f32 = 10.0;
/// A left hand on its way to the weapon or from it is at most this far off
/// (metres).
const TAKES: f32 = 0.06;

/// An arm or a weapon that is in the body for less than this (seconds) while the clip
/// turns it by more than this in a sixtieth of a second (degrees) swings past
/// the body. The way round it would turn its joints faster than their limit.
const PASSES: (f32, f32) = (0.1, 5.0);
/// A weapon in both hands that the clip turns by this much in a sixtieth of a
/// second (degrees) takes the arm that holds it second along. A shorter arm
/// turns farther for that, up to `LEAPS`.
const TAKEN: f32 = 5.0;

/// The joints at the upper ends of the arms' and the legs' bones. The next
/// joint is at the lower end.
const BONES: [usize; 8] = [3, 4, 6, 7, 9, 10, 12, 13];
/// A clip that changes the length of a bone by more than this share was made
/// for another skeleton.
const STRETCHED: f32 = 0.10;

/// How much the bone below `joint` is longer or shorter than at rest.
fn stretch(now: &Moment, rest: &[(Vec3, Quat)], joint: usize) -> f32 {
    let still = rest[joint].0.distance(rest[joint + 1].0);
    let long = now.joints[joint].0.distance(now.joints[joint + 1].0);
    (long / still.max(1e-3) - 1.0).abs()
}

/// An arm that points this far above the shoulder (degrees) folds the skin
/// between the shoulder and the neck.
const RAISED: f32 = 30.0;

/// What the original does in every moment.
pub struct Facts {
    near: usize,
    /// How far each weapon is from where the hand has it most of the time.
    out: [Vec<f32>; 2],
    turned: [Vec<f32>; 2],
    /// How far each joint turned since the moment before, for a sixtieth of
    /// a second (degrees).
    turns: Vec<Vec<f32>>,
    /// How far each hand is twisted against its forearm (degrees).
    twist: [Vec<f32>; 2],
    /// How far each hand is twisted against its upper arm (degrees).
    wrung: [Vec<f32>; 2],
    /// How far each upper arm is twisted against the chest (degrees).
    shoulder: [Vec<f32>; 2],
    /// How far from straight ahead each elbow bends (degrees).
    sideways: [Vec<f32>; 2],
    /// How far each foot is twisted against its shin (degrees).
    ankle: [Vec<f32>; 2],
    /// How far the higher upper arm points above the shoulder, seen from the
    /// chest (degrees).
    raised: Vec<f32>,
    /// Whether the second hand holds the weapon.
    both: Vec<bool>,
    /// How much longer or shorter than at rest the clip makes a bone at most,
    /// as a share of its length, and the joint at the bone's upper end.
    pub stretched: (f32, usize),
}

impl Facts {
    /// `stance` is how the original has each weapon in its ready stance.
    pub fn of(
        original: &[Moment],
        rest: &[(Vec3, Quat)],
        (weapons, stance): (&[[Option<InHand>; 2]], [Option<InHand>; 2]),
        both: Vec<bool>,
        step: f32,
    ) -> Facts {
        let per = (step * 60.0).max(1e-3);
        let mut turns = vec![vec![0.0; JOINTS.len()]];
        for pair in original.windows(2) {
            let turned = pair[0]
                .joints
                .iter()
                .zip(&pair[1].joints)
                .map(|(a, b)| a.1.angle_between(b.1).to_degrees() / per);
            turns.push(turned.collect());
        }
        let mut out = [Vec::new(), Vec::new()];
        let mut turned = [Vec::new(), Vec::new()];
        for s in 0..2 {
            let held: Vec<Option<InHand>> = weapons.iter().map(|w| w[s]).collect();
            let Some(most) = usual(&held) else {
                out[s] = vec![0.0; original.len()];
                turned[s] = vec![0.0; original.len()];
                continue;
            };
            out[s] = held
                .iter()
                .map(|w| w.map_or(0.0, |w| w.at.distance(most.at)))
                .collect();
            turned[s] = held
                .iter()
                .map(|w| {
                    let from = |usual: InHand| w.map_or(0.0, |w| w.turned(&usual));
                    from(most).max(stance[s].map_or(0.0, from))
                })
                .collect();
        }
        let twist = [3, 6].map(|arm| {
            original
                .iter()
                .map(|m| twisted(m, rest, [arm + 1, arm + 2], arm + 1).abs())
                .collect()
        });
        let wrung = [3, 6].map(|arm| {
            original
                .iter()
                .map(|m| {
                    let elbow = twisted(m, rest, [arm, arm + 1], arm + 1);
                    let wrist = twisted(m, rest, [arm + 1, arm + 2], arm + 1);
                    wrapped(elbow + wrist).abs()
                })
                .collect()
        });
        let shoulder = [3, 6].map(|arm| {
            (original.iter())
                .map(|m| twisted(m, rest, [1, arm], arm).abs())
                .collect()
        });
        let sideways =
            [3, 6].map(|arm| (original.iter()).map(|m| off_hinge(m, rest, arm)).collect());
        let ankle = [10, 13].map(|shin| {
            (original.iter())
                .map(|m| twisted(m, rest, [shin, shin + 1], shin).abs())
                .collect()
        });
        let raised = (original.iter())
            .map(|m| {
                let chest = m.joints[1].1 * rest[1].1.inverse();
                [3, 6]
                    .map(|arm| {
                        let way = (m.joints[arm + 1].0 - m.joints[arm].0).normalize_or_zero();
                        way.dot(chest * Vec3::Z).asin().to_degrees()
                    })
                    .into_iter()
                    .fold(-90.0, f32::max)
            })
            .collect();
        let stretched = (original.iter())
            .flat_map(|now| BONES.map(|bone| (stretch(now, rest, bone), bone)))
            .fold((0.0, 0), |a, b| if b.0 > a.0 { b } else { a });
        Facts {
            stretched,
            near: (NEAR_S / step).ceil() as usize,
            out,
            turned,
            turns,
            twist,
            wrung,
            shoulder,
            sideways,
            ankle,
            raised,
            both,
        }
    }

    /// Why nothing about the clip fits: it was made for other bones.
    pub fn foreign(&self) -> Option<String> {
        let (share, joint) = self.stretched;
        (share > STRETCHED).then(|| {
            format!(
                "the clip is for another skeleton: it changes the length of {} by {:.0}%",
                plain(JOINTS[joint].0),
                share * 100.0
            )
        })
    }

    fn most(&self, values: &[f32], at: usize) -> f32 {
        let to = (at + self.near + 1).min(values.len());
        values[at.saturating_sub(self.near).min(to)..to]
            .iter()
            .copied()
            .fold(0.0, f32::max)
    }

    /// Why a weapon may be off its hand, or in its fingers.
    pub fn hold(&self, side: usize, at: usize) -> Option<String> {
        let out = self.most(&self.out[side], at);
        let turned = self.most(&self.turned[side], at);
        if out > 0.10 {
            Some(format!(
                "the clip takes the weapon {:.0} cm out of the hand",
                out * 100.0
            ))
        } else if turned > TURNED {
            Some(format!(
                "the clip turns the weapon by {turned:.0}° in the hand"
            ))
        } else if out > OUT {
            Some(format!(
                "the clip moves the weapon {:.1} cm in the hand",
                out * 100.0
            ))
        } else {
            None
        }
    }

    /// Why the left hand may be `off` the right hand's weapon.
    pub fn second(&self, off: f32, at: usize) -> Option<String> {
        let (from, to) = (
            at.saturating_sub(self.near),
            (at + self.near).min(self.both.len() - 1),
        );
        self.leaps(3..9, at)
            .or_else(|| self.hold(1, at))
            .or_else(|| {
                let whole = (from..=to).all(|i| self.both[i]);
                (!whole && off < TAKES)
                    .then(|| "the left hand takes or leaves the weapon at that moment".into())
            })
    }

    /// Whether the limb jumps from key to key in the clip.
    fn leaps(&self, joints: std::ops::Range<usize>, at: usize) -> Option<String> {
        let (from, to) = (
            at.saturating_sub(self.near),
            (at + self.near).min(self.turns.len() - 1),
        );
        let (far, joint) = (from..=to)
            .flat_map(|i| joints.clone().map(move |j| (i, j)))
            .map(|(i, j)| (self.turns[i][j], j))
            .fold((0.0, 0), |a, b| if b.0 > a.0 { b } else { a });
        (far > LEAPS).then(|| {
            format!(
                "the clip turns {} by {far:.0}° in 1/60 s",
                plain(JOINTS[joint].0)
            )
        })
    }

    /// How fast `joints` turn up to this moment (degrees in a sixtieth of a
    /// second).
    fn swings(&self, joints: std::ops::Range<usize>, at: usize) -> f32 {
        let from = at.saturating_sub(self.near);
        let to = (at + 1).min(self.turns.len());
        (self.turns[from.min(to)..to].iter())
            .flat_map(|now| &now[joints.clone()])
            .copied()
            .fold(0.0, f32::max)
    }

    /// Why a blade, a hilt or a gun may touch the body for `lasts` seconds.
    pub fn weapon_passes(&self, what: &str, at: usize, lasts: f32) -> Option<String> {
        let fast = self.swings(3..9, at);
        (lasts < PASSES.0 && fast > PASSES.1).then(|| {
            format!(
                "the clip swings the {what} past the body, turning the arm by {fast:.0}° in \
                 1/60 s, and it touches the body for {:.0} ms",
                lasts * 1000.0
            )
        })
    }

    /// Why the arm of `side` may touch the body for `lasts` seconds.
    pub fn passes(&self, side: usize, at: usize, lasts: f32) -> Option<String> {
        let fast = self.swings(if side == 0 { 3..5 } else { 6..8 }, at);
        (lasts < PASSES.0 && fast > PASSES.1).then(|| {
            format!(
                "the clip swings the arm past the body, turning it by {fast:.0}° in 1/60 s, \
                 and it touches the body for {:.0} ms",
                lasts * 1000.0
            )
        })
    }

    fn twisted(&self, side: usize, at: usize) -> Option<String> {
        let twist = self.most(&self.twist[side], at);
        (twist > TWISTED).then(|| format!("the clip twists the wrist by {twist:.0}°"))
    }

    /// Whether a weapon in both hands takes the second arm along, which turns
    /// by `turn` more than the original's.
    fn taken(&self, turn: f32, at: usize) -> Option<String> {
        let from = at.saturating_sub(self.near);
        let to = (at + self.near + 1).min(self.both.len());
        let both = self.both[from.min(to)..to].iter().any(|both| *both);
        let fast = (self.turns[from.min(to)..to].iter())
            .map(|now| now[8])
            .fold(0.0, f32::max);
        (both && turn < LEAPS && fast > TAKEN).then(|| {
            format!(
                "both hands hold a weapon that the clip turns by {fast:.0}° in 1/60 s, \
                 and a shorter arm turns farther to stay on it"
            )
        })
    }

    /// Why a joint may jump by `turn`.
    pub fn joint(&self, joint: usize, turn: f32, at: usize) -> Option<String> {
        match joint {
            3..=5 => (self.twisted(0, at))
                .or_else(|| self.leaps(3..6, at))
                .or_else(|| self.taken(turn, at)),
            6..=8 => self.twisted(1, at).or_else(|| self.leaps(6..9, at)),
            9..=11 => self.leaps(9..12, at),
            12..=14 => self.leaps(12..15, at),
            _ => None,
        }
    }

    /// Why the skin beside a strap may fold over it.
    pub fn strap(&self, at: usize) -> Option<String> {
        let raised = self.most(&self.raised, at);
        (raised > RAISED)
            .then(|| format!("the clip raises the arm {raised:.0}° above the shoulder"))
    }

    /// Why a ring of a limb may collapse. Its name starts with the joint's.
    pub fn ring(&self, name: &str, at: usize) -> Option<String> {
        let side = usize::from(name.starts_with('r'));
        let arm = name
            .get(1..)
            .is_some_and(|n| n.starts_with("bicep") || n.starts_with("forearm"));
        if name[1..].starts_with("shin") {
            let twist = self.most(&self.ankle[side], at);
            return (twist > ANKLE)
                .then(|| format!("the clip twists the foot by {twist:.0}° against the shin"));
        }
        arm.then(|| {
            self.twisted(side, at)
                .or_else(|| {
                    let wrung = self.most(&self.wrung[side], at);
                    (wrung > WRUNG).then(|| {
                        format!("the clip twists the hand by {wrung:.0}° against the upper arm")
                    })
                })
                .or_else(|| {
                    let twist = self.most(&self.shoulder[side], at);
                    (twist > SHOULDER && name[1..].starts_with("bicep")).then(|| {
                        format!("the clip twists the upper arm by {twist:.0}° in the shoulder")
                    })
                })
                .or_else(|| {
                    let way = self.most(&self.sideways[side], at);
                    (way > SIDEWAYS.0)
                        .then(|| format!("the clip bends the elbow {way:.0}° off its hinge"))
                })
        })
        .flatten()
    }
}

/// A joint's name in plain words.
pub fn plain(joint: &str) -> String {
    let (side, rest) = match joint.split_at_checked(1) {
        Some(("l", rest)) => ("left ", rest),
        Some(("r", rest)) => ("right ", rest),
        _ => ("", joint),
    };
    let part = match rest {
        "bicep_g" => "upper arm",
        "forearm_g" => "forearm",
        "hand_g" => "hand",
        "thigh_g" => "thigh",
        "shin_g" => "shin",
        "foot_g" => "foot",
        "collar_g" => "collarbone",
        "pelvis_g" => "pelvis",
        "torsoupr_g" => "chest",
        "neck_g" => "neck",
        other => other,
    };
    format!("the {side}{part}")
}

/// Why a planted foot may slide: how far the original's slides, and how far
/// it turns meanwhile (degrees).
pub fn slides(slid: f32, limit: f32, turned: f32) -> Option<String> {
    if turned > PIVOT {
        Some(format!(
            "the clip turns the standing foot by {turned:.0}° on the floor"
        ))
    } else if slid > limit {
        Some(format!(
            "the clip slides the standing foot by {:.1} cm",
            slid * 100.0
        ))
    } else {
        None
    }
}

/// A foot of the original this far over the floor does not stand on it
/// (metres).
const HANGS: f32 = 0.015;

/// Why a foot may stand `high` over the floor (metres), where the original's
/// foot is `was` over it.
pub fn hangs(was: f32, high: f32) -> Option<String> {
    (was > HANGS && high <= was).then(|| {
        format!(
            "the original's own foot is {:.1} cm over the floor",
            was * 100.0
        )
    })
}

/// How much of its width the leg of a person loses at the knee: the bend in
/// degrees, and the loss that the scanned bodies of MHR show at that bend.
const NARROWS: [(f32, f32); 4] = [(100.0, 0.11), (117.0, 0.15), (132.0, 0.225), (147.0, 0.29)];
/// How far past the scans a knee may be.
const NARROWER: f32 = 0.03;

/// Why a leg may have `lost` a share of its width at the knee.
pub fn knee(original: &Moment, side: usize, lost: f32) -> Option<String> {
    let [hip, knee, ankle] = [9, 10, 11].map(|j| original.joints[j + 3 * side].0);
    let bend = (knee - hip).angle_between(ankle - knee).to_degrees();
    let real = match NARROWS.iter().position(|n| n.0 > bend) {
        Some(0) => return None,
        Some(at) => {
            let [(from, less), (to, more)] = [NARROWS[at - 1], NARROWS[at]];
            less + (more - less) * (bend - from) / (to - from)
        }
        None => NARROWS[NARROWS.len() - 1].1,
    };
    (lost <= real + NARROWER).then(|| {
        format!(
            "a scanned leg loses {:.0}% there with the knee bent by {bend:.0}°",
            real * 100.0
        )
    })
}

/// How the hand has the weapon most of the time: the moment that is nearest
/// to all others.
fn usual(held: &[Option<InHand>]) -> Option<InHand> {
    let some: Vec<InHand> = held.iter().flatten().copied().collect();
    let few: Vec<InHand> = some
        .iter()
        .step_by(some.len().div_ceil(40).max(1))
        .copied()
        .collect();
    let far = |a: &InHand| -> f32 {
        few.iter()
            .map(|b| (a.at.distance(b.at) * 300.0).min(90.0) + a.turned(b).min(90.0))
            .sum()
    };
    few.iter().copied().min_by(|a, b| far(a).total_cmp(&far(b)))
}

/// How far `joints[1]` is twisted against `joints[0]` about the bone that
/// begins at `fore`, against the body at rest (degrees).
fn twisted(now: &Moment, rest: &[(Vec3, Quat)], joints: [usize; 2], fore: usize) -> f32 {
    let away = |j: usize| (now.joints[j].1 * rest[j].1.inverse()).normalize();
    let axis = (rest[fore + 1].0 - rest[fore].0).normalize_or(Vec3::X);
    let under = away(joints[0]).inverse() * away(joints[1]);
    let half = Vec3::new(under.x, under.y, under.z)
        .dot(axis)
        .atan2(under.w);
    wrapped(2.0 * half.to_degrees())
}

/// How far from straight ahead the elbow of the arm that begins at `arm` bends
/// (degrees).
fn off_hinge(now: &Moment, rest: &[(Vec3, Quat)], arm: usize) -> f32 {
    let away = |j: usize| (now.joints[j].1 * rest[j].1.inverse()).normalize();
    let along = |j: usize| (rest[j + 1].0 - rest[j].0).normalize_or(Vec3::X);
    let axis = along(arm);
    let way = away(arm).inverse() * away(arm + 1) * along(arm + 1);
    let across = way - axis * way.dot(axis);
    if way.angle_between(axis).to_degrees() < SIDEWAYS.1 {
        return 0.0;
    }
    let front = Vec3::Y - axis * axis.y;
    across.angle_between(front).to_degrees()
}

/// An angle between -180 and 180 degrees.
fn wrapped(angle: f32) -> f32 {
    (angle + 180.0).rem_euclid(360.0) - 180.0
}
