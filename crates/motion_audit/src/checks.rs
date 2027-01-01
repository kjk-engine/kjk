//! The limits, and how the moments of a clip are held against them.

use glam::Vec3;
use serde::{Deserialize, Serialize};

use crate::clips::Kind;
use crate::facts::{self, Facts, knee};
use crate::subject::{CHEST, HANDS, Hold, JOINTS, Moment};

/// What the audit measures. Lengths are in metres.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Check {
    /// How far a planted sole slides over the floor in one step.
    FootSlide,
    /// How far a planted sole is over the floor.
    FootHigh,
    /// How far a planted sole is under the floor.
    FootLow,
    /// How far the lowest point of the body is under the floor, past the
    /// original.
    Sunk,
    /// How far the lowest point of the body is over the floor, while the
    /// original touches it.
    Floats,
    /// The gap between the palm and the grip.
    Palm,
    /// How far the farthest finger is from the grip.
    FingerGap,
    /// How deep a finger or the palm goes into the grip.
    FingerIn,
    /// How far the ends of the three last fingers are from the grip, on
    /// average.
    TipGap,
    /// How far the palm is turned away from the weapon that the hand touches
    /// (degrees).
    Away,
    /// The gap between the second hand and the weapon, while the original
    /// holds it with both hands.
    SecondHand,
    /// How deep the second hand goes into the weapon.
    SecondIn,
    /// How much deeper an arm goes into the body than in the original.
    ArmIn,
    /// The same for a blade.
    BladeIn,
    /// The same for the hilt or the gun.
    WeaponIn,
    /// How deep the hands and the wrists go into each other.
    Crossed,
    /// How far the wrist of a hand that holds something is bent (degrees).
    Bent,
    /// How much farther a joint turns in a sixtieth of a second than in the
    /// original (degrees).
    Jump,
    /// The same from the last frame of a loop to its first.
    Seam,
    /// How much farther a hand or an elbow moves in a tenth of a second than the
    /// clip moves it.
    Twitch,
    /// How much of its width a limb loses at its narrowest place (share).
    Collapse,
    /// How far skin comes out of the clothes.
    Bare,
    /// How much farther the clothes stand off the skin than at rest.
    Loose,
}

impl Check {
    pub const ALL: [Check; 23] = [
        Check::FootSlide,
        Check::FootHigh,
        Check::FootLow,
        Check::Sunk,
        Check::Floats,
        Check::Palm,
        Check::FingerGap,
        Check::FingerIn,
        Check::TipGap,
        Check::Away,
        Check::SecondHand,
        Check::SecondIn,
        Check::ArmIn,
        Check::BladeIn,
        Check::WeaponIn,
        Check::Crossed,
        Check::Bent,
        Check::Jump,
        Check::Seam,
        Check::Twitch,
        Check::Collapse,
        Check::Bare,
        Check::Loose,
    ];

    /// The most that passes. The owner set the limits of the feet, the
    /// hands and the depths. The others stand for "no joint jumps", "no
    /// limb collapses" and "no skin comes through clothes".
    pub fn limit(self) -> f32 {
        match self {
            Check::FootSlide => 0.02,
            Check::FootHigh | Check::FootLow | Check::Palm => 0.01,
            Check::Sunk | Check::Floats => 0.01,
            Check::FingerGap | Check::Crossed => 0.01,
            Check::TipGap => 0.015,
            Check::Away => 60.0,
            Check::FingerIn | Check::SecondIn => 0.003,
            Check::SecondHand => 0.02,
            Check::ArmIn | Check::BladeIn | Check::WeaponIn => 0.03,
            Check::Bent => 75.0,
            Check::Jump | Check::Seam => 15.0,
            Check::Twitch => 0.05,
            Check::Collapse => 0.25,
            Check::Bare => 0.002,
            Check::Loose => 0.015,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Check::FootSlide => "foot slides",
            Check::FootHigh => "sole over the floor",
            Check::FootLow => "sole under the floor",
            Check::Sunk => "body under the floor",
            Check::Floats => "body over the floor",
            Check::Palm => "palm off the grip",
            Check::FingerGap => "finger off the grip",
            Check::FingerIn => "finger in the grip",
            Check::TipGap => "fingertips off the grip",
            Check::Away => "palm turned away",
            Check::SecondHand => "second hand off the weapon",
            Check::SecondIn => "second hand in the weapon",
            Check::ArmIn => "arm in the body",
            Check::BladeIn => "blade in the body",
            Check::WeaponIn => "hilt or gun in the body",
            Check::Crossed => "hands in each other",
            Check::Bent => "wrist bent",
            Check::Jump => "joint jumps",
            Check::Seam => "loop jumps",
            Check::Twitch => "arm twitches",
            Check::Collapse => "limb collapses",
            Check::Bare => "skin through clothes",
            Check::Loose => "clothes off the skin",
        }
    }

    /// The value as the report writes it.
    pub fn told(self, value: f32) -> String {
        match self {
            Check::Jump | Check::Seam | Check::Away | Check::Bent => format!("{value:.0}°"),
            Check::Collapse => format!("{:.0}%", value * 100.0),
            Check::FingerIn | Check::SecondIn | Check::Bare | Check::Loose => {
                format!("{:.1} mm", value * 1000.0)
            }
            _ => format!("{:.1} cm", value * 100.0),
        }
    }
}

/// The worst value of one check in one clip.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Found {
    pub check: Check,
    pub value: f32,
    /// The same on the original body, where it can be measured.
    pub original: Option<f32>,
    /// When (seconds).
    pub at: f32,
    /// Where: a foot, a hand, a joint.
    pub what: String,
    /// What the clip itself does there that keeps every body from the limit.
    #[serde(default)]
    pub why: Option<String>,
    /// The worst value that has no such cause.
    #[serde(default)]
    pub open: f32,
}

impl Found {
    pub fn passes(&self) -> bool {
        self.value <= self.check.limit()
    }

    /// Past the limit, and everything past it comes from the clip.
    pub fn listed(&self) -> bool {
        !self.passes() && self.why.is_some() && self.open <= self.check.limit()
    }
}

/// How long a sole must stand still to count as planted (seconds).
const PLANTED_S: f32 = 0.08;
/// A foot stands with its toes at most this far up and at most this far down
/// (degrees).
const LIES: (f32, f32) = (45.0, 75.0);
/// A body that falls, rolls or lies has a part in the floor, or floats over
/// it, once it does so for this long (seconds).
const LYING_S: f32 = 0.1;
/// Nobody sees that a hand is in the other one for a shorter time than this
/// (seconds), up to this much deeper than the limit (metres).
const CROSSED_S: f32 = 0.05;
const CROSSED_MORE: f32 = 0.02;
/// A sole of the original this near to its floor and this slow (metres each
/// second over the ground) is planted.
const PLANTED: (f32, f32) = (0.015, 0.30);
/// An arm twitches when its hand or its elbow moves far within this time
/// (seconds) while the clip moves no hand and no elbow far, then and just before
/// it. That much more than the clip counts for nothing (share): an arm that goes
/// round the body or the other hand has a longer way.
const TWITCH_S: f32 = 0.1;
const TWITCH_MORE: f32 = 2.0;
/// The original holds its weapon with both hands while its second palm is
/// this near to it.
const HELD: f32 = 0.03;

/// The worst value of each check so far, and a cause that holds for the whole
/// clip.
struct Worst(Vec<Found>, Option<String>);

impl Worst {
    fn see(
        &mut self,
        check: Check,
        value: f32,
        original: Option<f32>,
        at: f32,
        what: impl Fn() -> String,
    ) {
        self.weigh(check, (value, original, at), what, || None);
    }

    /// The same with the cause that the clip may give for a value past the
    /// limit.
    fn weigh(
        &mut self,
        check: Check,
        (value, original, at): (f32, Option<f32>, f32),
        what: impl Fn() -> String,
        cause: impl Fn() -> Option<String>,
    ) {
        let why = if value > check.limit() {
            cause().or_else(|| self.1.clone())
        } else {
            None
        };
        let open = if why.is_some() { f32::MIN } else { value };
        let open = self
            .0
            .iter()
            .find(|f| f.check == check)
            .map_or(open, |f| f.open.max(open));
        match self.0.iter_mut().find(|f| f.check == check) {
            Some(found) if found.value >= value => found.open = open,
            Some(found) => {
                *found = Found {
                    check,
                    value,
                    original,
                    at,
                    what: what(),
                    why,
                    open,
                }
            }
            None => self.0.push(Found {
                check,
                value,
                original,
                at,
                what: what(),
                why,
                open,
            }),
        }
    }
}

const SIDES: [&str; 2] = ["left", "right"];
const PATCHES: [&str; 2] = ["heel", "ball"];
/// The hand without its palm and its fingers.
const OTHERS: [&str; 3] = ["heel of the hand", "back of the hand", "wrist"];
const FINGERS: [&str; 5] = [
    "thumb",
    "index finger",
    "middle finger",
    "ring finger",
    "little finger",
];

/// One clip on the tested body and on the original, moment by moment.
pub struct Pair<'a> {
    pub kind: Kind,
    /// Seconds from one moment to the next.
    pub step: f32,
    pub body: &'a [Moment],
    pub original: &'a [Moment],
    /// What the clip does on the original that no body can follow.
    pub facts: &'a Facts,
    /// Whether the original's second hand holds the weapon, where the
    /// original has no palm of its own to measure.
    pub second_held: Option<&'a [bool]>,
    pub ring_name: &'a dyn Fn(usize) -> String,
    pub place_name: &'a dyn Fn(usize) -> String,
    pub part_name: &'a dyn Fn(usize) -> String,
    pub arm_name: &'a dyn Fn(usize) -> String,
}

/// Which moments each sole of the original stands still in, and how fast
/// the ground runs under the original (metres each second).
///
/// The floor of a staged scene is not at the model's root, so there a sole is
/// planted wherever it stands still.
fn planted(
    moments: &[Moment],
    step: f32,
    (gait, staged): (bool, bool),
) -> ([[Vec<bool>; 2]; 2], Vec3) {
    let count = moments.len();
    let floor = moments
        .iter()
        .flat_map(|m| m.sole_low.iter().flatten())
        .fold(f32::MAX, |a, &b| a.min(b))
        .clamp(-0.03, 0.03);
    let speed = |i: usize, s: usize, p: usize| -> Vec3 {
        let (a, b) = (i.saturating_sub(1), (i + 1).min(count - 1));
        let time = (b - a).max(1) as f32 * step;
        ((moments[b].soles[s][p] - moments[a].soles[s][p]) / time).with_z(0.0)
    };
    let low =
        |i: usize, s: usize, p: usize| staged || moments[i].sole_low[s][p] - floor < PLANTED.0;
    let mut ground = Vec3::ZERO;
    if gait {
        let mut seen: Vec<Vec3> = Vec::new();
        for i in 0..count {
            for s in 0..2 {
                for p in 0..2 {
                    if low(i, s, p) {
                        seen.push(speed(i, s, p));
                    }
                }
            }
        }
        let mut middle = |axis: usize| {
            seen.sort_by(|a, b| a[axis].total_cmp(&b[axis]));
            seen.get(seen.len() / 2).map_or(0.0, |v| v[axis])
        };
        ground = Vec3::new(middle(0), middle(1), 0.0);
    }
    let still = [0, 1].map(|s| {
        [0, 1].map(|p| {
            (0..count)
                .map(|i| low(i, s, p) && (speed(i, s, p) - ground).length() < PLANTED.1)
                .collect()
        })
    });
    (still, ground)
}

/// How the ground runs under the original (metres each second) while the clip
/// walks or runs in place.
pub fn ground(original: &[Moment], step: f32, gait: bool) -> Vec3 {
    if gait && !original.is_empty() {
        planted(original, step, (gait, false)).1
    } else {
        Vec3::ZERO
    }
}

/// The runs of `true` that last at least `least` moments.
fn runs(flags: &[bool], least: usize) -> Vec<std::ops::Range<usize>> {
    let mut found = Vec::new();
    let mut from = None;
    for i in 0..=flags.len() {
        match (from, flags.get(i).copied().unwrap_or(false)) {
            (None, true) => from = Some(i),
            (Some(start), false) => {
                if i - start >= least {
                    found.push(start..i);
                }
                from = None;
            }
            _ => {}
        }
    }
    found
}

fn slide(
    moments: &[Moment],
    run: &std::ops::Range<usize>,
    (s, p): (usize, usize),
    ground: Vec3,
    step: f32,
) -> f32 {
    let at =
        |i: usize| (moments[i].soles[s][p] - ground * (i - run.start) as f32 * step).with_z(0.0);
    let mut most = 0.0f32;
    for i in run.clone() {
        for j in run.start..i {
            most = most.max(at(i).distance(at(j)));
        }
    }
    most
}

/// Whether a foot with its heel and its ball there lies on its heel or on its
/// toes, as that of a body on its back or its belly. It carries nothing, and
/// what does is measured with the rest of the body.
fn lies([heel, ball]: [Vec3; 2]) -> bool {
    let up = (ball - heel).normalize_or_zero().z.asin().to_degrees();
    !(-LIES.1..LIES.0).contains(&up)
}

/// How far a sole goes another way than the original's while that stands.
fn parts(
    body: &[Moment],
    original: &[Moment],
    run: &std::ops::Range<usize>,
    (s, p): (usize, usize),
) -> f32 {
    let at = |i: usize| (body[i].soles[s][p] - original[i].soles[s][p]).with_z(0.0);
    let mut most = 0.0f32;
    for i in run.clone() {
        for j in run.start..i {
            most = most.max(at(i).distance(at(j)));
        }
    }
    most
}

/// The least of `far` in every `long` moments that follow each other, with the
/// moment that has it: what the eye can see of a fast fall or roll.
fn lasting(count: usize, long: usize, far: &dyn Fn(usize) -> f32) -> Vec<(f32, usize)> {
    let long = long.min(count);
    (0..=count - long)
        .filter_map(|from| {
            (from..from + long)
                .map(|i| (far(i), i))
                .min_by(|a, b| a.0.total_cmp(&b.0))
        })
        .collect()
}

/// How far a foot turns about the way up while it stands (radians).
fn pivot(moments: &[Moment], run: &std::ops::Range<usize>, s: usize) -> f32 {
    let way = |i: usize| {
        (moments[i].soles[s][1] - moments[i].soles[s][0])
            .with_z(0.0)
            .normalize_or_zero()
    };
    let first = way(run.start);
    run.clone()
        .map(|i| way(i).angle_between(first))
        .filter(|a| a.is_finite())
        .fold(0.0, f32::max)
}

/// The worst value of every check that applies to the clip, and how much
/// longer the body's strides are than the original's.
pub fn measure(pair: &Pair) -> (Vec<Found>, Option<f32>) {
    let mut worst = Worst(Vec::new(), pair.facts.foreign());
    let count = pair.body.len().min(pair.original.len());
    if count == 0 {
        return (Vec::new(), None);
    }
    let (body, original, step) = (&pair.body[..count], &pair.original[..count], pair.step);
    let time = |i: usize| i as f32 * step;

    // Feet.
    let least = (PLANTED_S / step).round().max(2.0) as usize;
    let staged = pair.kind.staged;
    let (still, original_ground) = planted(original, step, (pair.kind.gait, staged));
    let all: Vec<((usize, usize), std::ops::Range<usize>)> = (0..2)
        .flat_map(|s| (0..2).map(move |p| (s, p)))
        .flat_map(|(s, p)| {
            runs(&still[s][p], least)
                .into_iter()
                .map(move |r| ((s, p), r))
        })
        .collect();
    let mut ground = Vec3::ZERO;
    let mut stride = None;
    if pair.kind.gait && !all.is_empty() {
        let (mut sum, mut long) = (Vec3::ZERO, 0.0);
        for ((s, p), run) in &all {
            let (a, b) = (run.start, run.end - 1);
            sum += (body[b].soles[*s][*p] - body[a].soles[*s][*p]).with_z(0.0);
            long += (b - a) as f32 * step;
        }
        ground = sum / long.max(1e-6);
        if original_ground.length() > 0.2 {
            stride = Some(ground.length() / original_ground.length());
        }
    }
    for ((s, p), run) in all.iter().filter(|_| !pair.kind.air) {
        let value = if staged {
            parts(body, original, run, (*s, *p))
        } else {
            slide(body, run, (*s, *p), ground, step)
        };
        let was = slide(original, run, (*s, *p), original_ground, step);
        let turns = [original, body].map(|moments| pivot(moments, run, *s).to_degrees());
        let what = || {
            format!(
                "{} {}, turns {:.0}° (was {:.0}°)",
                SIDES[*s], PATCHES[*p], turns[1], turns[0]
            )
        };
        let cause = || facts::slides(was, Check::FootSlide.limit(), turns[0]);
        worst.weigh(
            Check::FootSlide,
            (value, Some(was), time(run.start)),
            what,
            cause,
        );
        for i in run.clone() {
            // A foot that rolls over its heel or its toes stands on them.
            let was = original[i].foot_low[*s];
            let floor = if staged { was } else { 0.0 };
            let high = body[i].foot_low[*s] - floor;
            let cause = || facts::hangs(was, high).filter(|_| !staged);
            if staged || !lies(original[i].soles[*s]) {
                worst.weigh(
                    Check::FootHigh,
                    (high, Some(was), time(i)),
                    || SIDES[*s].into(),
                    cause,
                );
            }
            worst.see(Check::FootLow, -high, Some(-was), time(i), || {
                SIDES[*s].into()
            });
        }
    }
    if !pair.kind.air {
        let sunk = |i: usize| {
            if staged {
                original[i].low - body[i].low
            } else {
                -body[i].low - (-original[i].low).max(0.0)
            }
        };
        let floats = |i: usize| {
            if staged {
                body[i].low - original[i].low
            } else if original[i].low < 0.005 {
                body[i].low.max(0.0)
            } else {
                0.0
            }
        };
        let long = (LYING_S / step).round().max(1.0) as usize;
        let mut see = |check: Check, far: &dyn Fn(usize) -> f32, was: f32| {
            for (value, i) in lasting(count, long, far) {
                let lowest = || (pair.part_name)(body[i].low_at);
                worst.see(check, value, Some(was * original[i].low), time(i), lowest);
            }
        };
        see(Check::Sunk, &sunk, -1.0);
        see(Check::Floats, &floats, 1.0);
    }

    // Hands.
    let both = |i: usize| both(original, pair.second_held, i);
    for i in 0..count {
        for (s, side) in SIDES.iter().enumerate() {
            if let Some(hold) = body[i].holds[s] {
                let was = original[i].holds[s];
                see_hold(&mut worst, hold, was, (time(i), side), &|| {
                    pair.facts.hold(s, i)
                });
            }
        }
        let held = both(i);
        if let Some(second) = body[i]
            .second
            .filter(|_| held && pair.kind.held.two_handed())
        {
            let was = original[i].second;
            see_shape(&mut worst, second, was, (time(i), "second"), &|| {
                pair.facts.second(0.0, i)
            });
            let gap = |h: Hold| h.palm.max(0.0);
            let deep = |h: Hold| -h.rest.into_iter().fold(h.near(), f32::min);
            let cause = || pair.facts.second(gap(second), i);
            worst.weigh(
                Check::SecondHand,
                (gap(second), was.map(gap), time(i)),
                String::new,
                cause,
            );
            let which = || {
                let deepest = (0..5)
                    .min_by(|&a, &b| second.fingers[a].total_cmp(&second.fingers[b]))
                    .unwrap_or(0);
                let other = (0..3).find(|&i| second.rest[i] <= -deep(second));
                if let Some(other) = other {
                    OTHERS[other].into()
                } else if second.palm < second.fingers[deepest] {
                    "palm".into()
                } else {
                    FINGERS[deepest].into()
                }
            };
            let cause = || pair.facts.second(0.0, i);
            worst.weigh(
                Check::SecondIn,
                (deep(second), was.map(deep), time(i)),
                which,
                cause,
            );
        }
    }

    // What goes into the body.
    let deeper = |s: usize, i: usize| body[i].arm_in[s] - original[i].arm_in[s];
    let past = |s: usize, i: &usize| deeper(s, *i) > Check::ArmIn.limit();
    let blade = |i: usize| body[i].blade_in - original[i].blade_in;
    let cut = |i: &usize| blade(*i) > Check::BladeIn.limit();
    let hilt = |i: usize| body[i].weapon_in - original[i].weapon_in;
    let in_it = |i: &usize| hilt(*i) > Check::WeaponIn.limit();
    for i in 0..count {
        for (s, side) in SIDES.iter().enumerate() {
            let was = original[i].arm_in[s];
            let what = || {
                let [arm, into] = [body[i].arm_at[s], body[i].arm_into[s]].map(pair.arm_name);
                format!("{side} {arm}, in the {into}")
            };
            let cause = || {
                let before = (0..i).rev().take_while(|i| past(s, i)).count();
                let after = (i..count).take_while(|i| past(s, i)).count();
                pair.facts.passes(s, i, (before + after) as f32 * step)
            };
            let found = (deeper(s, i), Some(was), time(i));
            worst.weigh(Check::ArmIn, found, what, cause);
        }
        let (now, was) = (body[i].blade_in, original[i].blade_in);
        if now > 0.0 || was > 0.0 {
            let cause = || {
                let before = (0..i).rev().take_while(cut).count();
                let after = (i..count).take_while(cut).count();
                (pair.facts).weapon_passes("blade", i, (before + after) as f32 * step)
            };
            let found = (blade(i), Some(was), time(i));
            worst.weigh(Check::BladeIn, found, String::new, cause);
        }
        let cause = || {
            let before = (0..i).rev().take_while(in_it).count();
            let after = (i..count).take_while(in_it).count();
            (pair.facts).weapon_passes("weapon", i, (before + after) as f32 * step)
        };
        let found = (hilt(i), Some(original[i].weapon_in), time(i));
        worst.weigh(Check::WeaponIn, found, String::new, cause);
        for (s, side) in SIDES.iter().enumerate() {
            let second = s == 0 && both(i) && pair.kind.held.two_handed();
            if body[i].holds[s].is_some() || second {
                let [now, was] = [&body[i], &original[i]].map(|moment| moment.bent[s]);
                worst.see(Check::Bent, now, Some(was), time(i), || (*side).into());
            }
        }
    }

    // Both hands.
    let long = (CROSSED_S / step).round().max(1.0) as usize;
    let crossed = |i: usize| body[i].crossed;
    let brief = (0..count).map(|i| (crossed(i) - CROSSED_MORE, i));
    for (value, i) in lasting(count, long, &crossed).into_iter().chain(brief) {
        let was = Some(original[i].crossed);
        worst.see(Check::Crossed, value, was, time(i), String::new);
    }

    // Joints. The limit holds for a sixtieth of a second.
    let turned = |a: &Moment, b: &Moment, j: usize| {
        (a.joints[j].1.angle_between(b.joints[j].1)).to_degrees()
    };
    // A thigh rolls with its knee's hinge, which Jedi Academy's shin carries
    // (`asset_ja::rig`), so it may turn as far as the original's shin.
    // While both hands hold one weapon, a swing takes both arms along. Each
    // joint of them may then turn as far as the fastest one of the original's
    // arms.
    let arms = |j: usize| (3..=8).contains(&j);
    let turned_there = |(a, b): (&Moment, &Moment), j: usize, both: bool| {
        let own = turned(a, b, j);
        if JOINTS[j].0.ends_with("thigh_g") {
            own.max(turned(a, b, j + 1))
        } else if both && arms(j) {
            (3..=8).map(|j| turned(a, b, j)).fold(own, f32::max)
        } else {
            own
        }
    };
    for i in 1..count {
        for (j, joint) in JOINTS.iter().enumerate() {
            let now = turned(&body[i - 1], &body[i], j) / (step * 60.0);
            let was = turned_there((&original[i - 1], &original[i]), j, both(i - 1) || both(i))
                / (step * 60.0);
            let cause = || pair.facts.joint(j, now - was, i);
            worst.weigh(
                Check::Jump,
                (now - was, Some(was), time(i)),
                || joint.0.into(),
                cause,
            );
        }
    }
    let back = (TWITCH_S / step).round().max(1.0) as usize;
    // How far a hand or an elbow moves against the chest until moment `i`.
    let moves = |moments: &[Moment], joint: usize, i: usize| {
        let [a, b] = [i.saturating_sub(back), i].map(|i| {
            let (chest, turn) = moments[i].joints[CHEST];
            turn.inverse() * (moments[i].joints[joint].0 - chest)
        });
        a.distance(b)
    };
    let arms = [0, 1].map(|s| [(HANDS[s], "hand"), (HANDS[s] - 1, "elbow")]);
    for i in back..count {
        let was = (arms.iter().flatten())
            .flat_map(|(joint, _)| [i, i - back].map(|i| moves(original, *joint, i)))
            .fold(0.0, f32::max);
        for (side, joints) in SIDES.iter().zip(arms) {
            for (joint, name) in joints {
                let value = moves(body, joint, i) - TWITCH_MORE * was;
                worst.see(Check::Twitch, value, Some(was), time(i), || {
                    format!("{side} {name}")
                });
            }
        }
    }
    if pair.kind.looped && count > 2 {
        for (j, joint) in JOINTS.iter().enumerate() {
            let now = turned(&body[count - 1], &body[0], j);
            let was = turned_there((&original[count - 1], &original[0]), j, both(0));
            worst.see(Check::Seam, now - was, Some(was), 0.0, || joint.0.into());
        }
    }

    // Skin.
    for i in 0..count {
        for (which, (share, ring)) in body[i].rings.into_iter().enumerate() {
            let lost = 1.0 - share;
            let was = 1.0 - original[i].rings[which].0;
            let ring = || (pair.ring_name)(ring);
            let cause = || {
                let ring = ring();
                let side = usize::from(ring.starts_with('r'));
                // The ring at a knee, or one of a thigh above it.
                let bent = which > 0 || ring[1..].starts_with("thigh");
                (pair.facts.ring(&ring, i))
                    .or_else(|| knee(&original[i], side, lost).filter(|_| bent))
            };
            worst.weigh(Check::Collapse, (lost, Some(was), time(i)), ring, cause);
        }
        worst.see(Check::Loose, body[i].loose, None, time(i), || {
            (pair.place_name)(body[i].loose_at)
        });
        let place = || (pair.place_name)(body[i].bare_at);
        let cause = || pair.facts.strap(i);
        worst.weigh(Check::Bare, (body[i].bare, None, time(i)), place, cause);
    }
    (worst.0, stride)
}

/// Whether the original holds its weapon with both hands. `held` says it
/// where the original has no palm of its own to measure.
pub fn both(original: &[Moment], held: Option<&[bool]>, i: usize) -> bool {
    match held {
        Some(held) => held.get(i).copied().unwrap_or(false),
        None => original[i].second.is_some_and(|hold| hold.palm < HELD),
    }
}

/// A hand this near to a weapon touches it (metres).
const TOUCHES: f32 = 0.008;

/// Whether the hand lies round what it touches, and not beside it or with its
/// back to it.
fn see_shape(
    worst: &mut Worst,
    hold: Hold,
    was: Option<Hold>,
    (at, side): (f32, &str),
    cause: &dyn Fn() -> Option<String>,
) {
    let tips = |h: Hold| h.tips[2..].iter().map(|far| far.max(0.0)).sum::<f32>() / 3.0;
    let away = |h: Hold| if h.near() < TOUCHES { h.away } else { 0.0 };
    worst.weigh(
        Check::TipGap,
        (tips(hold), was.map(tips), at),
        || side.into(),
        cause,
    );
    worst.weigh(
        Check::Away,
        (away(hold), was.map(away), at),
        || side.into(),
        cause,
    );
}

fn see_hold(
    worst: &mut Worst,
    hold: Hold,
    was: Option<Hold>,
    (at, side): (f32, &str),
    cause: &dyn Fn() -> Option<String>,
) {
    let far = |h: Hold| {
        // The thumb and the index finger may lie along a gun or a hilt.
        (2..5).fold((0.0f32, 2), |best, f| {
            if h.fingers[f] > best.0 {
                (h.fingers[f], f)
            } else {
                best
            }
        })
    };
    let deep = |h: Hold| {
        let parts = h.fingers.into_iter().chain([h.palm]).chain(h.rest);
        parts.enumerate().fold(
            (f32::MIN, 5),
            |best, (f, d)| {
                if -d > best.0 { (-d, f) } else { best }
            },
        )
    };
    let name = |f: usize| match f {
        6.. => OTHERS[(f - 6).min(2)],
        _ => FINGERS.get(f).copied().unwrap_or("palm"),
    };
    worst.weigh(
        Check::Palm,
        (hold.palm.max(0.0), was.map(|h| h.palm.max(0.0)), at),
        || side.into(),
        cause,
    );
    let (gap, finger) = far(hold);
    worst.weigh(
        Check::FingerGap,
        (gap, was.map(|h| far(h).0), at),
        || format!("{side} {}", name(finger)),
        cause,
    );
    see_shape(worst, hold, was, (at, side), cause);
    let (depth, finger) = deep(hold);
    worst.weigh(
        Check::FingerIn,
        (depth, was.map(|h| deep(h).0), at),
        || format!("{side} {}", name(finger)),
        cause,
    );
}
