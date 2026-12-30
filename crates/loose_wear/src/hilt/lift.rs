//! A hilt on the belt lies on the loose cloth below it, and on the floor.
//!
//! A hilt hangs from a loop at the hip, outside of a skirt. `super::swing` works out how it
//! hangs against the body, and it does not know the loose cloth. When a skirt spreads, the
//! lower part of such a hilt would go through the cloth. So `Lift` turns the hilt outward
//! about its loop until it lies on the cloth, and lets it fall back when the cloth falls back.
//! Cloth that bulges out beside the loop moves the loop outward too.
//!
//! The cloth of a skirt does not feel the hilt on the belt (`Wearing::set_weapons`), and
//! the hilt follows the cloth of the same frame. So the two cannot push each other up in
//! turns.

use std::collections::HashSet;

use asset_odyssey::model::ModelIr;
use character_gen::cloth::{WornGuide, WornMesh};
use glam::{Quat, Vec3};
use loose::Frame;
use wide::f32x4;

use super::hang::Pose;
use super::stand_off::SUNK_BY;
use super::{HiltStowShape, HipRig};
use crate::dressed::{ClothMesh, Garments};
use crate::skin::to_mat4;
use crate::wearing::Wearing;

/// The hilt keeps this distance from the drawn cloth, in metres.
const ROOM: f32 = 0.002;

/// The hilt keeps this distance from the floor, in metres. A skirt on the floor lies in it.
const FLOOR_ROOM: f32 = 0.008;

/// Cloth closer to the loop than this hardly turns the hilt, in metres. A small fold there
/// would turn it far.
const LEVER: f32 = 0.06;

/// A point of the cloth beside the hilt, beyond one of its ends or close to the loop counts for
/// this much less for each metre. So the hilt does not jump when a fold comes under it.
const BESIDE: f32 = 2.0;

/// Points farther beside the middle line of the hilt than this do not count, in metres.
const WIDE: f32 = 0.06;

/// The cloth turns the hilt by at most this angle, in radians. Cloth that flies up higher hangs
/// over the hilt.
const MOST: f32 = 1.7;

/// Cloth turns the hilt by at most this much in a second, in radians. Cloth that comes up
/// faster goes through the hilt for a moment.
const FAST: f32 = 15.0;

/// Cloth that bulges out beside the loop moves the loop outward by at most this much, in metres,
/// and at this speed in metres per second.
const MOST_OUT: f32 = 0.13;
const FAST_OUT: f32 = 2.0;

/// The loop goes back to its place at this speed, in metres per second.
const BACK: f32 = 0.5;

/// The part of the hilt from its upper end to this far below the loop feels the cloth that
/// moves the loop. Cloth up to `BAND` beyond this part counts less (`BESIDE`). Both are in
/// metres.
const NEAR: f32 = 0.02;
const BAND: f32 = 0.06;

/// Gravity in metres per second squared.
const GRAVITY: f32 = 9.81;

/// How fast the fall of a hilt dies away, as a part of the damping that would just stop it
/// without a swing.
const DAMPING: f32 = 0.6;

/// The longest step of the fall, in seconds.
const STEP: f32 = 1.0 / 240.0;

/// What a hilt on the belt lies on in one frame.
#[derive(Clone, Copy)]
pub struct Under<'a> {
    pub garments: &'a Garments,
    /// The cloth after its step in this frame.
    pub wearing: &'a Wearing,
    /// The model's place in the world, and the height of the floor there.
    pub model: Frame,
    pub floor: Option<f32>,
}

/// The points of the skirts at both hips.
#[derive(Debug, Clone, Default)]
pub struct Hips {
    /// The nodes from the root of the body down to the pelvis.
    chain: Vec<usize>,
    /// For the right and the left hip, the fine meshes and the places in `Drape::drawn` of the
    /// points that may come below a hilt.
    lower: [Vec<[u32; 2]>; 2],
    /// The points above them, up to the seam of the skirt.
    upper: [Vec<[u32; 2]>; 2],
}

/// On which side of the hilt a point of the cloth is.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
enum Side {
    /// The point is not near the hilt.
    #[default]
    Away,
    /// The hilt lies on it, or can come to lie on it.
    Under,
    /// It hangs over the hilt, and the hilt stays under it.
    Over,
}

/// How the cloth holds one hilt on the belt from frame to frame.
#[derive(Debug, Clone, Default)]
pub struct Lift {
    /// How far the cloth moves the loop outward, in metres.
    out: f32,
    /// How far the hilt is turned outward from the way that it hangs without the cloth, in
    /// radians, and how fast that changes in a second.
    turn: f32,
    speed: f32,
    /// How far the cloth turned it in the last frame.
    asked: f32,
    /// The way of the hilt without the cloth in the last frame, in the hip frame.
    along: Option<Vec3>,
    /// The places in the world of the points `Hips::lower` and `Hips::upper` that are at most
    /// `WIDE` beside the hilt in this frame. The lower ones have their number in `Hips::lower` too.
    lower: Vec<(u32, Vec3)>,
    upper: Vec<Vec3>,
    /// The side of the hilt on which each point of `Hips::lower` was in the last frame.
    sides: Vec<Side>,
}

/// `pose` with its lower end turned outward by `angle` radians. The hilt also moves out by as
/// much as keeps the part above its loop from the belly.
fn turned(pose: &Pose, shape: &HiltStowShape, angle: f32) -> Pose {
    let axis = pose.along.cross(pose.out).normalize_or(Vec3::Y);
    let turn = Quat::from_axis_angle(axis, angle);
    Pose {
        top: pose.top + pose.out * (shape.d_above * angle.sin()).max(0.0),
        along: (turn * pose.along).normalize(),
        out: (turn * pose.out).normalize(),
    }
}

/// `pose`, in the world, raised and turned until the whole hilt is above the floor at the
/// height `floor`. It turns in the upright plane that it hangs in.
fn above(pose: Pose, shape: &HiltStowShape, floor: Option<f32>) -> Pose {
    /// How much a hilt that hangs straight down prefers to turn outward.
    const OUTWARD: f32 = 0.2;
    let Some(floor) = floor else {
        return pose;
    };
    let ground = floor + shape.radius + FLOOR_ROOM;
    let mut top = pose.top;
    top.z = top.z.max(ground);
    let high = top.z - ground;
    let least = -high / shape.below().max(0.01);
    let most = high / shape.d_above.max(0.01);
    let up = pose.along.z.clamp(least.max(-1.0), most.min(1.0));
    if up == pose.along.z {
        return Pose { top, ..pose };
    }
    let level = |v: Vec3| Vec3::new(v.x, v.y, 0.0);
    let way = (level(pose.along) + level(pose.out) * OUTWARD).normalize_or(Vec3::X);
    let along = way * (1.0 - up * up).max(0.0).sqrt() + Vec3::Z * up;
    Pose::about(top, along, pose.out)
}

/// How far the cloth at the places `cloth` beside a hilt moves its loop outward, in metres. The
/// hilt hangs at `pose`.
fn bulge(pose: &Pose, shape: &HiltStowShape, cloth: impl Iterator<Item = Vec3>) -> f32 {
    let beside = pose.along.cross(pose.out);
    let radius = shape.radius;
    let most = cloth.fold(0.0f32, |most, point| {
        let d = point - pose.top;
        let (aside, low) = (d.dot(beside).abs(), d.dot(pose.along));
        let beyond = (low - NEAR).max(-shape.d_above - low);
        if beyond > BAND {
            return most;
        }
        let half = (radius * radius - aside * aside).max(0.0).sqrt();
        let apart = (aside - radius).max(0.0) + beyond.max(0.0);
        most.max(d.dot(pose.out) + half - apart * BESIDE)
    });
    (most - SUNK_BY).clamp(0.0, MOST_OUT)
}

/// How far the cloth at the places `cloth` turns a hilt outward that hangs at `pose`, in
/// radians. The hilt is turned by `turn` now, or `turn` is None in the first frame. `sides` has
/// the side of the hilt on which each point was in the last frame.
///
/// Only cloth that comes up from below turns the hilt. Otherwise the hilt would jump through a
/// fold that flies up beside it and then hangs over it.
fn lifts(
    pose: &Pose,
    shape: &HiltStowShape,
    cloth: &[(u32, Vec3)],
    turn: Option<f32>,
    sides: &mut [Side],
) -> f32 {
    let beside = pose.along.cross(pose.out);
    let radius = shape.radius + ROOM;
    let below = shape.below();
    // The outline of the hilt from its middle to the place where it falls by `BESIDE`,
    // and from there on a straight line.
    let edge = radius * BESIDE / (1.0 + BESIDE * BESIDE).sqrt();
    let level = edge / BESIDE;
    let turn = turn.unwrap_or(MOST).min(MOST);
    let mut most = 0.0f32;
    let same = f32x4::splat;
    for points in cloth.chunks(4) {
        let get = |axis: usize| {
            let d = |k: usize| points[k.min(points.len() - 1)].1[axis] - pose.top[axis];
            f32x4::new(std::array::from_fn(d))
        };
        let d = [get(0), get(1), get(2)];
        let along = |way: Vec3| d[0] * same(way.x) + d[1] * same(way.y) + d[2] * same(way.z);
        let aside = along(beside).abs();
        let (low, out) = (along(pose.along), along(pose.out));
        let far = (low * low + out * out).sqrt();
        let near = far.simd_ge(same(LEVER * 0.5)) & far.simd_lt(same(below + WIDE));
        if near.none() {
            (points.iter()).for_each(|point| sides[point.0 as usize] = Side::Away);
            continue;
        }
        let round = (same(radius * radius) - aside * aside)
            .fast_max(f32x4::ZERO)
            .sqrt();
        let falls = same(level) - (aside - same(edge)) * same(BESIDE);
        let half = aside.simd_lt(same(edge)).select(round, falls);
        let beyond =
            (same(LEVER) - far).fast_max(f32x4::ZERO) + (far - same(below)).fast_max(f32x4::ZERO);
        let half = half - beyond * same(BESIDE);
        // The angle of each point, and the angle between it and the middle line of a hilt that
        // lies on it.
        let at = out.atan2(low).to_array();
        let half = (half / far).fast_max(-f32x4::ONE).fast_min(f32x4::ONE);
        let half = half.asin().to_array();
        // Cloth that touches the hilt keeps its side.
        let touches = aside.simd_le(same(radius)) & far.simd_le(same(below + radius));
        let (near, touches) = (near.to_bitmask(), touches.to_bitmask());
        for (k, point) in points.iter().enumerate() {
            let side = &mut sides[point.0 as usize];
            if near & (1 << k) == 0 {
                *side = Side::Away;
                continue;
            }
            let (at, half) = (at[k], half[k]);
            // Cloth over the hilt that has sunk into it by a quarter of its width comes under it.
            let stays = *side == Side::Under && touches & (1 << k) != 0 && at <= MOST;
            *side = if stays || at - half.max(0.0) * 0.5 <= turn {
                Side::Under
            } else {
                Side::Over
            };
            if *side == Side::Under {
                most = most.max((at + half).min(MOST));
            }
        }
    }
    most
}

impl Lift {
    /// Lays the hilt of `shape` on `side` of the body on the cloth of this frame and on the
    /// floor, `seconds` after the last frame. With `None` it lies there at once. `pose` is how
    /// it hangs without the loose cloth, in the hip frame (`HipRig`).
    pub fn follow(
        &mut self,
        (shape, rig, side): (&HiltStowShape, &HipRig, usize),
        pose: Pose,
        under: Under,
        seconds: Option<f32>,
    ) -> Pose {
        let locals = under.wearing.body_locals();
        let hips = &under.garments.hips;
        let pelvis = (hips.chain.iter())
            .filter_map(|&node| locals.get(node))
            .fold(under.model, |at, local| at.then(*local));
        let hip = pelvis.then(Frame::new(Vec3::ZERO, rig.turn));
        let hangs = Pose {
            top: hip.point(pose.top),
            along: hip.rotation * pose.along,
            out: hip.rotation * pose.out,
        };
        let hangs = above(hangs, shape, under.floor);
        let [lower, upper] = [&hips.lower, &hips.upper].map(|points| &points[side.min(1)]);
        self.sides.resize(lower.len(), Side::Away);
        self.lower.clear();
        self.upper.clear();
        if let Some(drape) = under.wearing.drape() {
            let place = |&[mesh, at]: &[u32; 2]| drape.drawn(mesh as usize)[at as usize].0;
            let lower = (0..).zip(lower.iter().map(place));
            self.beside(&hangs, lower, upper.iter().map(place));
        }
        self.lay(shape, hangs, (hip, under.floor), seconds)
    }

    /// Takes over those points of the cloth in the world that are beside the hilt.
    fn beside(
        &mut self,
        hangs: &Pose,
        lower: impl Iterator<Item = (u32, Vec3)>,
        upper: impl Iterator<Item = Vec3>,
    ) {
        let beside = hangs.along.cross(hangs.out);
        let near = |point: &Vec3| (*point - hangs.top).dot(beside).abs() <= WIDE;
        self.upper.extend(upper.filter(near));
        for (number, point) in lower {
            if near(&point) {
                self.lower.push((number, point));
            } else {
                self.sides[number as usize] = Side::Away;
            }
        }
    }

    /// Lays the hilt on the cloth at `lower` and `upper` and on the floor. Without the cloth it
    /// would hang at `hangs` in the world. `hip` is the hip frame in the world.
    fn lay(
        &mut self,
        shape: &HiltStowShape,
        mut hangs: Pose,
        (hip, floor): (Frame, Option<f32>),
        seconds: Option<f32>,
    ) -> Pose {
        let places = self.lower.iter().map(|(_, point)| *point);
        let out = bulge(&hangs, shape, places.chain(self.upper.iter().copied()));
        self.out = match seconds {
            Some(seconds) => out
                .max(self.out - BACK * seconds)
                .min(self.out + FAST_OUT * seconds),
            None => out,
        };
        hangs.top += hangs.out * self.out;
        let back = hip.inverse();
        let known = self.moved(back.rotation * hangs.along, back.rotation * hangs.out);
        let seconds = seconds.filter(|_| known);
        let turn = seconds.map(|_| self.turn);
        let lifts = lifts(&hangs, shape, &self.lower, turn, &mut self.sides);
        self.fall(shape, lifts, seconds);
        let lies = above(turned(&hangs, shape, self.turn), shape, floor);
        Pose {
            top: back.point(lies.top),
            along: back.rotation * lies.along,
            out: back.rotation * lies.out,
        }
    }

    /// Takes over how far the body or its own swing moved the hilt since the last frame. The hilt
    /// would hang `along` without the cloth, and `out` is its way outward. A hilt that lies on
    /// the cloth stays where it was, and only its distance from the way without the cloth
    /// changes. Returns false in the first frame.
    fn moved(&mut self, along: Vec3, out: Vec3) -> bool {
        let Some(before) = self.along.replace(along) else {
            return false;
        };
        let moved = before.dot(out).atan2(before.dot(along));
        for turn in [&mut self.turn, &mut self.asked] {
            if *turn > 0.0 {
                *turn = (*turn + moved).clamp(0.0, MOST);
            }
        }
        true
    }

    /// Lets the hilt fall for `seconds` on cloth that turns it by `lifts` at the end. With `None`
    /// it lies on the cloth at once.
    fn fall(&mut self, shape: &HiltStowShape, lifts: f32, seconds: Option<f32>) {
        let Some(seconds) = seconds else {
            (self.turn, self.speed, self.asked) = (lifts, 0.0, lifts);
            return;
        };
        let old = self.asked;
        let lifts = lifts.min(old.max(self.turn) + FAST * seconds);
        self.asked = lifts;
        if seconds <= 0.0 || (self.turn == 0.0 && lifts == 0.0 && old == 0.0) {
            (self.turn, self.speed) = (self.turn.max(lifts), 0.0);
            return;
        }
        // The turn is a pendulum that falls back to 0. The steps use its exact course, so
        // their length does not matter.
        let rate = (GRAVITY / shape.percussion.max(0.05)).sqrt();
        let (fade, swing) = (DAMPING * rate, (1.0 - DAMPING * DAMPING).sqrt() * rate);
        let steps = (seconds / STEP).ceil().clamp(1.0, 64.0);
        let h = seconds / steps;
        let (sin, cos) = (swing * h).sin_cos();
        let keep = (-fade * h).exp();
        let rise = (lifts - old) / seconds;
        for step in 1..=steps as u32 {
            let (x, v) = (self.turn, self.speed);
            let b = (v + fade * x) / swing;
            self.turn = keep * (x * cos + b * sin);
            self.speed = keep * ((b * swing - fade * x) * cos - (x * swing + fade * b) * sin);
            let cloth = old + (lifts - old) * step as f32 / steps;
            if self.turn <= cloth {
                // The hilt goes down with the cloth. Cloth that comes up does not throw it.
                self.turn = cloth;
                self.speed = self.speed.max(rise.min(0.0));
            }
        }
        if lifts == 0.0 && self.turn < 1e-3 && self.speed.abs() < 0.05 {
            (self.turn, self.speed) = (0.0, 0.0);
        }
    }
}

impl Hips {
    /// Finds the points on the dressed body `ir`. `meshes` are the fine meshes of the pattern.
    /// `skirts` are the guides that hang around the hips.
    pub(crate) fn of<'a>(
        ir: &ModelIr,
        skirts: impl Iterator<Item = &'a WornGuide>,
        meshes: &[ClothMesh],
    ) -> Hips {
        /// The cloth lies at most this far above the hip and below it, and this far over the
        /// middle of the body to the other side, in metres. The cloth above the loop never
        /// comes under the hilt.
        const UP: f32 = 0.12;
        const DOWN: f32 = 0.60;
        const OVER: f32 = 0.02;
        let mut hips = Hips::default();
        let mut node = ir.node_index(asset_odyssey::hooks::PELVIS);
        while let Some(at) = node {
            hips.chain.push(at);
            node = ir.nodes[at].parent;
        }
        hips.chain.reverse();
        let skirts: Vec<_> = skirts.flat_map(|worn| &worn.meshes).collect();
        // Many points of a mesh lie at the same place, with other normals or other places in the
        // texture. The cloth moves them together, so one of them is enough.
        let mut known = HashSet::new();
        for (side, thigh) in ["rthigh_g", "lthigh_g"].into_iter().enumerate() {
            let Some(hip) = ir.node_index(thigh) else {
                continue;
            };
            let hip = to_mat4(&ir.nodes[hip].world).w_axis.truncate();
            for (k, cloth) in meshes.iter().enumerate() {
                let Some(mesh) = ir.meshes.get(cloth.mesh) else {
                    continue;
                };
                let world = to_mat4(&ir.nodes[mesh.node].world);
                let own: Vec<_> = skirts.iter().filter(|own| own.mesh == cloth.mesh).collect();
                for (at, &point) in cloth.points.iter().enumerate() {
                    let loose = |own: &&&WornMesh| own.share.get(point as usize) > Some(&0.0);
                    let Some(&p) = mesh.positions.get(point as usize) else {
                        continue;
                    };
                    let p = world.transform_point3(Vec3::from_array(p));
                    let near = p.x * hip.x.signum() > -OVER && (-DOWN..UP).contains(&(p.z - hip.z));
                    let place = (p * 1e4).round().as_ivec3();
                    if near && own.iter().any(loose) && known.insert((side, k, place)) {
                        let below = p.z <= hip.z;
                        let points = if below {
                            &mut hips.lower
                        } else {
                            &mut hips.upper
                        };
                        points[side].push([k as u32, at as u32]);
                    }
                }
            }
        }
        hips
    }
}
