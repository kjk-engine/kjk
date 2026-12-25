//! The feet of an actor in a staged cutscene.
//!
//! There the clips put every actor on marks in the scene, and the floor is
//! wherever KOTOR's own body has its soles. This body's legs are a little
//! longer or shorter than that body's, so each foot goes to where the
//! original's is in the same pose. A leg that is nearly straight moves the
//! whole body for that. A bent one bends more or less, so that an actor on a
//! chair stays on it. An actor who kneels has the original's knees on the floor,
//! and the shins turn about them.

use glam::{Quat, Vec3};

use crate::feet::{bend, sole};
use crate::original::Original;
use crate::physique::{Leg, Physique};
use crate::pose::{Pose, Skeleton, smooth};

/// A sole this far over the other one carries nothing, and one this near
/// carries the body (metres).
const CARRIES: (f32, f32) = (0.10, 0.02);
/// A knee bent this far (degrees) takes up the whole difference, and one this
/// straight none of it.
const BENT: (f32, f32) = (70.0, 35.0);
/// How far a leg leans from the way up (as the height of the hip over the
/// ankle, in lengths of the way between them) that carries nothing, and one
/// that carries the body.
const UPRIGHT: (f32, f32) = (0.5, 0.8);
/// A knee joint this far over the lower sole carries nothing, and one this near
/// kneels (metres).
const KNEELS: (f32, f32) = (0.28, 0.16);
/// How much of its length a leg may use.
const STRAIGHT: f32 = 0.999;

/// The middle of a sole's points and the height of the lowest.
fn place(points: &[Vec3]) -> (Vec3, f32) {
    let sum: Vec3 = points.iter().sum();
    (
        sum / points.len().max(1) as f32,
        points.iter().map(|p| p.z).fold(f32::MAX, f32::min),
    )
}

/// How far the middle of the original's sole is from this body's at rest, in
/// the foot's space, left and right.
pub fn apart(original: &Original, legs: &[Leg; 2], skeleton: &Skeleton) -> [Vec3; 2] {
    let rest = &Pose::new(skeleton, skeleton.rest.clone());
    let soles = original.soles(skeleton, rest);
    [0, 1].map(|side| {
        let leg = &legs[side];
        let way = place(&soles[side]).0 - place(&sole(leg, rest)).0;
        rest.global[leg.foot].turn.inverse() * way
    })
}

/// Puts the feet of `pose` where KOTOR's own body has them in it.
pub fn follow(physique: &Physique, pose: &mut Pose) {
    let Some(original) = &physique.original else {
        return;
    };
    let soles = original.soles(&physique.skeleton, pose);
    let places = soles.each_ref().map(|points| place(points));
    let floor = places[0].1.min(places[1].1);
    let knees = original.knees(&physique.skeleton, pose);
    let kneels = knees.map(|knee| smooth(KNEELS.0, KNEELS.1, knee.z - floor));
    let mut turns = [Quat::IDENTITY; 2];
    let mut goals = [Vec3::ZERO; 2];
    let mut carries = [0.0; 2];
    let (mut raise, mut sum) = (0.0, 0.0);
    for (side, leg) in physique.legs.iter().enumerate() {
        let (middle, low) = places[side];
        let (here, lowest) = place(&sole(leg, pose));
        let turn = pose.global[leg.foot].turn;
        let way = (middle - here - turn * physique.apart[side]).with_z(low - lowest);
        let [hip, knee, ankle] = [leg.thigh, leg.shin, leg.foot].map(|j| pose.at(j));
        let bent = (knee - hip).angle_between(ankle - knee).to_degrees();
        turns[side] = turn;
        goals[side] = ankle + way;
        let up = (hip.z - ankle.z) / hip.distance(ankle).max(1e-3);
        let stands = smooth(CARRIES.0, CARRIES.1, low - floor);
        carries[side] = stands * smooth(UPRIGHT.0, UPRIGHT.1, up) * (1.0 - kneels[side]);
        raise += carries[side] * smooth(BENT.0, BENT.1, bent) * way.z;
        sum += stands;
    }
    raise /= sum.max(1e-3);
    // A leg that is too short for its place brings the body down.
    for ((leg, goal), carries) in physique.legs.iter().zip(&goals).zip(carries) {
        let hip = pose.at(leg.thigh);
        let across = (*goal - hip).with_z(0.0).length_squared();
        let long = leg.length * STRAIGHT;
        let highest = goal.z + (long * long - across).max(0.0).sqrt();
        raise -= (hip.z + raise - highest).max(0.0) * carries;
    }
    // The knees carry a body that kneels.
    let most = kneels[0].max(kneels[1]);
    if most > 0.0 {
        let ways = [0, 1].map(|side| knees[side].z - pose.at(physique.legs[side].shin).z);
        let way = (ways[0] * kneels[0] + ways[1] * kneels[1]) / (kneels[0] + kneels[1]);
        raise += (way - raise) * most;
    }
    if raise != 0.0 {
        pose.shift(physique.root, Vec3::Z * raise);
        pose.update();
    }
    for (side, leg) in physique.legs.iter().enumerate() {
        let (goal, turn, kneels) = (goals[side], turns[side], kneels[side]);
        let here = pose.at(leg.foot);
        bend(leg, pose, goal.lerp(here, kneels), turn);
        if kneels > 0.0 {
            // The shin turns about the knee until the foot has its height.
            let way = pose.at(leg.foot) - pose.at(leg.shin);
            let long = way.length();
            let up = (way.z + (goal.z - here.z) * kneels).clamp(-long, long);
            let out = (long * long - up * up).max(0.0).sqrt();
            let there = way.with_z(0.0).normalize_or_zero() * out + Vec3::Z * up;
            let arc = Quat::from_rotation_arc(
                way.normalize_or(Vec3::Y),
                there.normalize_or(way.normalize_or(Vec3::Y)),
            );
            pose.turn(leg.shin, arc * pose.global[leg.shin].turn);
            pose.update();
            pose.turn(leg.foot, turn);
            pose.update();
        }
    }
}
