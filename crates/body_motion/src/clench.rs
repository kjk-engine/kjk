//! A bare hand that closes to a fist.
//!
//! The clips were made for hands of a few flat faces. A punch leaves their
//! fingers half open and the thumb under them, which only shows on a hand
//! with real fingers. `Physique` closes each hand to a fist once: the fingers
//! bend until they lie in the palm, and the thumb lies across them. `bare`
//! lays the hand there while the clip bends its fingers nearly that far. An
//! open hand and a hand at ease bend as far as the clip bends them.
//!
//! Jedi Academy moves the fingers of its own body, which opens the hand for a
//! Force push and closes it for a punch. `bare` lays the same bends on the
//! fingers here.

use std::collections::HashSet;

use glam::{Affine3A, FloatExt, Quat, Vec3};

use crate::figure::{Figure, Part, Side};
use crate::finger::{Angles, Finger};
use crate::grip::close;
use crate::near::Field;
use crate::physique::{Arm, Physique};
use crate::pose::{Joint, Pose, smooth};

/// How far the knuckle and the middle joint of the four fingers bend
/// together in a clip when the fist begins to close, and when it is closed
/// (radians).
const CLOSES: (f32, f32) = (2.44, 2.76);
/// The bends of a knuckle and a middle joint in a fist (radians).
const KNUCKLE: f32 = 1.4;
const MIDDLE: f32 = 1.8;
/// How far each of them may go.
const BENDS: [(f32, f32); 2] = [(1.0, 1.6), (1.4, 2.05)];
const THUMB: [(f32, f32); 3] = [(-0.7, 1.1), (-0.1, 1.4), (-1.1, 1.1)];
/// How far the fingers of a body bend, as in `body_fit::Fingers` (radians).
pub type Fingers = [[[f32; 2]; 2]; 2];

/// The bends of Jedi Academy's index finger and of its other fingers in its
/// base pose. Clips that do not move the fingers leave them there.
const BASE: [[f32; 2]; 2] = [[0.80, 0.14], [1.0, 0.59]];
/// How far a finger is from there when the hand begins to follow it, and when
/// it follows it wholly (radians).
const MOVED: (f32, f32) = (0.05, 0.25);
/// The bends of the four fingers of a hand at ease, about those of KOTOR's
/// `pause1`.
const EASE: [[f32; 2]; 4] = [[0.26, 0.52], [0.36, 0.62], [0.45, 0.70], [0.52, 0.76]];
/// How much of a fist the fingers make while they are spread as the hand was
/// modelled, and when they lie side by side.
const SPREADS: (f32, f32) = (0.15, 0.6);
/// How far to the side a clip may move a finger from there (radians).
const ASIDE: f32 = 0.3;
/// How much of a fist the fingers make when the thumb begins to go over them,
/// and when it lies on them.
const THUMB_OVER: (f32, f32) = (0.55, 1.0);
/// Skin that lies on skin goes this far into it (metres).
const PRESSED: f32 = 0.0015;
/// The forearm behind the wrist that belongs to the hand here (metres).
const CUFF: f32 = 0.03;

/// The skin of a hand in its own space. The fingers of `without` shrink to
/// their knuckles, which closes the skin where they were.
fn skin(
    figure: &Figure,
    (side, back, fingers): (Side, Joint, &[Finger]),
    nodes: &[Affine3A],
    without: &HashSet<u8>,
) -> Vec<[Vec3; 3]> {
    let wrist = back.inverse().at;
    let mut posed = Vec::new();
    figure.skin(nodes, &mut posed);
    let point = |i: u32| {
        let part = figure.parts[i as usize];
        let at = back.point(posed[i as usize]);
        match part {
            Part::Finger(s, n) if s == side && without.contains(&n) => {
                let knuckle = nodes[fingers[usize::from(n)].joints[0]];
                back.point(knuckle.translation.into())
            }
            _ if part.hand(side) => at,
            Part::Forearm(s) if s == side && at.length() < CUFF => at,
            _ => back.point(wrist),
        }
    };
    (figure.layers.iter())
        .flat_map(|l| &l.triangles)
        .map(|t| t.map(point))
        .filter(|[a, b, c]| a != b && b != c && c != a)
        .collect()
}

/// The turns of the finger joints in a fist, the thumb first.
pub(crate) fn fist(physique: &Physique, side: Side) -> Vec<Angles> {
    let arm = &physique.arms[side.index()];
    let skeleton = &physique.skeleton;
    let hand = skeleton.rest_global[arm.hand];
    let back = hand.inverse();
    let mut nodes: Vec<Affine3A> = skeleton.rest_global.iter().map(|j| j.affine()).collect();
    let field = |nodes: &[Affine3A], without: &[u8]| {
        let without = without.iter().copied().collect();
        let skin = skin(
            &physique.figure,
            (side, back, &arm.fingers),
            nodes,
            &without,
        );
        Field::new(&skin, 0.003, (0.03, 0.25))
    };
    let palm = field(&nodes, &[0, 1, 2, 3, 4]);
    let off = |x: f32, from: f32, wide: f32| ((x - from) / wide).powi(2);
    let steps = |(low, high): (f32, f32), count: usize| {
        (0..count).map(move |i| low + (high - low) * i as f32 / (count - 1) as f32)
    };
    let mut angles = vec![[0.0; 3]; 5];
    for (finger, angles) in arm.fingers.iter().zip(&mut angles).skip(1) {
        let mut best = f32::MAX;
        for knuckle in steps(BENDS[0], 13) {
            for middle in steps(BENDS[1], 14) {
                let tried = [knuckle, middle, finger.nestle];
                finger.write(
                    &mut nodes,
                    finger.place(skeleton, hand, finger.turns(tried)),
                );
                let [_, _, end] = finger.nearest(&nodes, back, &palm);
                let cost = off(end, -PRESSED, 0.002).min(50.0)
                    + off(knuckle, KNUCKLE, 0.15)
                    + off(middle, MIDDLE, 0.2);
                if cost < best {
                    best = cost;
                    *angles = tried;
                }
            }
        }
    }
    // The fingers lie side by side.
    for joint in 0..2 {
        let was: Vec<f32> = angles.iter().map(|a| a[joint]).collect();
        for (number, angles) in angles.iter_mut().enumerate().skip(1) {
            let near = [number.max(2) - 1, number, (number + 1).min(4)];
            angles[joint] = near.iter().map(|&n| was[n]).sum::<f32>() / 3.0;
        }
    }
    for (finger, a) in arm.fingers.iter().zip(&angles).skip(1) {
        finger.write(&mut nodes, finger.place(skeleton, hand, finger.turns(*a)));
    }
    let closed = field(&nodes, &[0]);
    // The end of the thumb lies on the middle bones of the index finger and
    // the middle finger.
    let line = |number: usize| {
        let finger = &arm.fingers[number];
        finger
            .line(finger.place(skeleton, hand, finger.turns(angles[number])))
            .map(|p| back.point(p))
    };
    let [index, second] = [line(1), line(2)];
    let bone = |l: &[Vec3; 4]| l[1].lerp(l[2], 0.55);
    let [from, to] = [bone(&index), bone(&second)];
    let thumb = &arm.fingers[0];
    let mut try_one = |tried: Angles| {
        let joints = thumb.place(skeleton, hand, thumb.turns(tried));
        thumb.write(&mut nodes, joints);
        let [low, middle, end] = thumb.nearest(&nodes, back, &closed);
        let deep = |far: f32, most: f32| ((-most - far).max(0.0) / 0.001).powi(2);
        let tip = back.point(thumb.line(joints)[3]);
        let along = (tip - from).dot(to - from) / (to - from).length_squared();
        let there = from.lerp(to, along.clamp(0.0, 1.0));
        (tip.distance(there) / 0.012).powi(2)
            + (end.max(0.0) / 0.003).powi(2)
            // The whole thumb lies close, without a hole under it.
            + 0.5 * (middle.max(0.0) / 0.004).powi(2)
            + deep(end, PRESSED)
            + deep(middle, PRESSED)
            + 0.1 * deep(low, 0.004)
            + 0.1 * off(tried[1], 0.7, 0.5)
    };
    let mut found: Vec<(f32, Angles)> = Vec::new();
    for knuckle in steps(THUMB[0], 9) {
        for middle in steps(THUMB[1], 8) {
            for spread in steps(THUMB[2], 9) {
                let tried = [knuckle, middle, spread];
                found.push((try_one(tried), tried));
            }
        }
    }
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut best = found[0];
    for from in found.into_iter().take(6) {
        let mut now = from;
        let mut step = 0.12;
        while step > 0.005 {
            let start = now;
            for axis in 0..3 {
                for way in [step, -step] {
                    let mut tried = start.1;
                    tried[axis] = (tried[axis] + way).clamp(THUMB[axis].0, THUMB[axis].1);
                    let cost = try_one(tried);
                    if cost < now.0 {
                        now = (cost, tried);
                    }
                }
            }
            if now.0 >= start.0 {
                step *= 0.5;
            }
        }
        if now.0 < best.0 {
            best = now;
        }
    }
    angles[0] = best.1;
    angles
}

/// The fingers of a bare hand. They bend as far as the clip bends them, each
/// about its own hinges, and close to a fist as far as the clip closes them.
/// `other` is how far another body bends its fingers in the pose, and how much
/// of that counts. A hand that no clip of that body moved is at ease.
pub(crate) fn bare(
    physique: &Physique,
    arm: &Arm,
    pose: &mut Pose,
    other: Option<([[f32; 2]; 2], f32)>,
) {
    let skeleton = &physique.skeleton;
    let mut bends: [Angles; 4] = std::array::from_fn(|number| {
        let finger = &arm.fingers[number + 1];
        let turns = finger.joints.map(|j| pose.local[j].turn);
        let [knuckle, middle, spread] = finger.angles(skeleton, turns);
        let aside = (spread - finger.splay()).clamp(-ASIDE, ASIDE);
        [knuckle, middle, aside]
    });
    let closed = |bends: &[Angles; 4]| bends.iter().map(|b| b[0] + b[1]).sum::<f32>() / 4.0;
    let mut fingers: Vec<[Quat; 2]> = (arm.fingers.iter())
        .map(|finger| finger.joints.map(|j| pose.local[j].turn))
        .collect();
    if let Some(([index, others], share)) = other.filter(|other| other.1 > 0.0) {
        let moved = (index.iter().chain(&others).zip(BASE.iter().flatten()))
            .map(|(now, base)| (now - base).abs())
            .fold(0.0, f32::max);
        let moved = smooth(MOVED.0, MOVED.1, moved);
        for (number, bend) in bends.iter_mut().enumerate() {
            let own = if number == 0 { index } else { others };
            for joint in 0..2 {
                let to = EASE[number][joint].lerp(own[joint], moved);
                bend[joint] = bend[joint].lerp(to, share);
            }
            bend[2] *= 1.0 - share;
        }
        let thumb = &arm.fingers[0];
        let open = thumb.turns(thumb.rest());
        let over = closed(&bends) / (KNUCKLE + MIDDLE);
        let over = smooth(THUMB_OVER.0, THUMB_OVER.1, over);
        for (joint, turn) in fingers[0].iter_mut().enumerate() {
            let to = open[joint].slerp(arm.fist[0][joint], over);
            *turn = turn.slerp(to, share).normalize();
        }
    }
    // Straight fingers are spread as the hand was modelled, and closed ones lie
    // side by side.
    let closed = closed(&bends);
    let spread = smooth(SPREADS.1, SPREADS.0, closed / (KNUCKLE + MIDDLE));
    for (number, [knuckle, middle, aside]) in bends.into_iter().enumerate() {
        let finger = &arm.fingers[number + 1];
        let spread = finger.nestle.lerp(finger.splay() + aside, spread);
        fingers[number + 1] = finger.turns([knuckle, middle, spread]);
    }
    let fist = smooth(CLOSES.0, CLOSES.1, closed);
    for (turns, fist_turns) in fingers.iter_mut().zip(&arm.fist) {
        for (turn, to) in turns.iter_mut().zip(fist_turns) {
            *turn = turn.slerp(*to, fist).normalize();
        }
    }
    close(arm, pose, &fingers, 1.0);
    pose.update();
}
