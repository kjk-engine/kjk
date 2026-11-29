//! A hilt swinging on its belt loop: a rigid rod hung from the loop, two
//! points stepped 240 times a second in the hip frame (`Swing`). Its
//! resting pose (`hang::rest_pose`) is where it starts, what it is pulled
//! back toward, and the middle of the cone it may swing in.

use bevy::prelude::*;

use super::hang::{Around, CONTACT_MARGIN, LOOP_LENGTH, Pose, frame};
use super::{HiltKind, HiltStowShape, HipRig, Tapered, closest_between_tapered};

/// The swing is stepped at most this many times a second, in steps of one
/// length within a frame.
const STEPS_A_SECOND: f32 = 240.0;

/// A frame is stepped in at least one and at most this many steps.
const MOST_STEPS: u32 = 8;

/// Gravity's pull (metres a second, a second).
const GRAVITY: f32 = 9.81;

/// How fast the swing dies away on the right hip (a share of its speed a
/// second, as `e` to the minus this). The left hip's dies away
/// `LEFT_DAMPING` times as fast, so that two hilts worn together do not
/// swing in step.
const DAMPING: f32 = 7.5;
const LEFT_DAMPING: f32 = 1.04;

/// The share of the pelvis's change of speed and turn the hilt feels: at
/// its lower point, and at its loop. The rest of the change moves the
/// hilt with the pelvis.
const INERTIA_LOW: f32 = 0.40;
const INERTIA_TOP: f32 = 0.25;

/// The fastest the pelvis is taken to move (metres a second) and turn
/// (degrees a second) for the hilt's swing. A teleport, a jump cut or a
/// flip's spin does not throw the hilt about.
const PELVIS_SPEED_MOST: f32 = 10.0;
const PELVIS_TURN_MOST: f32 = 2900.0;

/// How fast the lower point is pulled back toward its resting place (a
/// share of the distance a second, as `e` to the minus this).
const REST_PULL: f32 = 4.0;

/// How far (degrees) the hilt may swing from its resting pose: forward,
/// back (a double-bladed hilt farther back), outward and inward.
const CONE_FORE: f32 = 25.0;
const CONE_AFT: f32 = 25.0;
const CONE_AFT_DOUBLE: f32 = 45.0;
const CONE_OUT: f32 = 25.0;
const CONE_IN: f32 = 4.0;

/// How fast a point sliding along the body slows (as `DAMPING`).
const FRICTION: f32 = 12.0;

/// A push on the hilt below the loop moves the lower point by the push
/// times the lower point's distance over the push's, at most this many
/// times the push. Nearer the loop than `LEVER_FROM` of the lower point's
/// distance, the loop's point is pushed instead.
const LEVER_MOST: f32 = 3.0;
const LEVER_FROM: f32 = 0.25;

/// How many times a step pushes the hilt out of the body.
const CONTACT_PASSES: usize = 2;

/// The speed (metres a second) the lower point is given back and down
/// when the hilt is put on the belt, so it settles against the leg.
const SETTLE_SPEED: f32 = 0.20;

/// A hilt state older than this (seconds) is not stepped on but started
/// again at rest: the body was not drawn in between.
const GAP_MOST: f32 = 0.25;

/// A pelvis that moved farther than this (metres) in one frame was
/// placed somewhere else: the hilt starts again at rest.
const JUMP_MOST: f32 = 5.0;

/// A rigid move of the hip frame within one step: points of the frame
/// before the step, in the frame after it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shift {
    turn: Quat,
    by: Vec3,
}

impl Shift {
    const NONE: Shift = Shift {
        turn: Quat::IDENTITY,
        by: Vec3::ZERO,
    };

    fn apply(&self, p: Vec3) -> Vec3 {
        self.turn * p + self.by
    }
}

/// A hilt's swing on its loop. Its two points are in the hip frame: the
/// hilt's axis at the loop's height (`top`) and its centre of percussion
/// (`low`), each with where it was one step before.
#[derive(Clone, Debug, PartialEq)]
pub struct Swing {
    top: [Vec3; 2],
    low: [Vec3; 2],
    /// The hip frame in the world (Bevy's space) when last stepped.
    pelvis: (Vec3, Quat),
    /// The hip frame's move within each step of the last frame.
    shift: Shift,
    /// The capsules and resting pose of the last frame, to step between.
    capsules: Vec<Tapered>,
    rest: Pose,
    /// When it was last stepped (view ms).
    ms: f64,
    /// A speed (metres a second) given to the lower point on the next step.
    kick: Vec3,
}

/// What a swing is stepped with: the hilt, its body and side, the body
/// around it now, its resting pose now, the hip frame in the world (Bevy's
/// space), and the way down in the hip frame.
pub struct Moment<'a> {
    pub shape: &'a HiltStowShape,
    pub rig: &'a HipRig,
    pub side: usize,
    pub around: &'a Around,
    pub rest: Pose,
    pub pelvis: (Vec3, Quat),
    pub gravity: Vec3,
    /// View ms.
    pub ms: f64,
}

impl Swing {
    /// A swing at rest at `at`'s resting pose, settling against the leg
    /// when `settle` (a hilt just put on the belt).
    pub fn new(at: &Moment, settle: bool) -> Swing {
        let low = at.rest.top + at.rest.along * at.shape.percussion;
        let (forward, _) = frame(at.rig, at.side, at.around.down);
        let kick = if settle {
            (at.around.down - forward)
                .try_normalize()
                .unwrap_or(Vec3::ZERO)
                * SETTLE_SPEED
        } else {
            Vec3::ZERO
        };
        Swing {
            top: [at.rest.top; 2],
            low: [low; 2],
            pelvis: at.pelvis,
            shift: Shift::NONE,
            capsules: at.around.capsules.clone(),
            rest: at.rest,
            ms: at.ms,
            kick,
        }
    }

    /// Whether the swing must start again at rest for `at`: too long since
    /// it was last stepped, time gone back, or the pelvis moved too far.
    pub fn stale(&self, at: &Moment) -> bool {
        let seconds = ((at.ms - self.ms) / 1000.0) as f32;
        !(0.0..=GAP_MOST).contains(&seconds)
            || self.pelvis.0.distance(at.pelvis.0) > JUMP_MOST
            || self.capsules.len() != at.around.capsules.len()
    }

    /// Where the hilt hangs now.
    pub fn pose(&self) -> Pose {
        let along = (self.low[0] - self.top[0])
            .try_normalize()
            .unwrap_or(self.rest.along);
        let out = (self.rest.out - along * self.rest.out.dot(along))
            .try_normalize()
            .unwrap_or(self.rest.out);
        Pose {
            top: self.top[0],
            along,
            out,
        }
    }

    /// Steps the swing on to `at` and says where the hilt hangs. Paused
    /// (no time gone by), it stays where it is.
    pub fn step(&mut self, at: &Moment) -> Pose {
        let dt = ((at.ms - self.ms) / 1000.0) as f32;
        if dt <= 0.0 {
            return self.pose();
        }
        let steps = ((dt * STEPS_A_SECOND).ceil() as u32).clamp(1, MOST_STEPS);
        let h = dt / steps as f32;
        let shift = step_shift(self.pelvis, at.pelvis, steps, h);
        let damping = DAMPING * if at.side == 1 { LEFT_DAMPING } else { 1.0 };
        let keep = (-damping * h).exp();
        let gravity = at.gravity * GRAVITY * h * h;
        let pull = 1.0 - (-REST_PULL * h).exp();
        let shape = at.shape;
        let belt = at.rig.belt(at.side, shape.kind);
        let aft_most = if shape.kind == HiltKind::Double {
            CONE_AFT_DOUBLE
        } else {
            CONE_AFT
        };
        let kick = std::mem::take(&mut self.kick) * h;
        for k in 1..=steps {
            let share = k as f32 / steps as f32;
            let capsules: Vec<Tapered> = (self.capsules.iter())
                .zip(&at.around.capsules)
                .map(|(was, now)| Tapered {
                    ends: [0, 1].map(|end| was.ends[end].lerp(now.ends[end], share)),
                    radii: now.radii,
                })
                .collect();
            let rest = Pose {
                top: self.rest.top.lerp(at.rest.top, share),
                along: self
                    .rest
                    .along
                    .lerp(at.rest.along, share)
                    .try_normalize()
                    .unwrap_or(at.rest.along),
                out: at.rest.out,
            };
            // The frame's change of motion since the step before, felt in
            // part (`INERTIA_LOW`, `INERTIA_TOP`).
            let felt = |p: Vec3, inertia: f32| p + (shift.apply(p) - self.shift.apply(p)) * inertia;
            let top = felt(self.top[0], INERTIA_TOP);
            let low = felt(self.low[0], INERTIA_LOW);
            let top_next = top + (self.top[0] - self.top[1]) * keep + gravity;
            // The lower point feels gravity along the resting axis only, so
            // the resting pose is where the hilt comes to rest. Swung off it,
            // the hilt is pulled back as by gravity.
            let along_rest = rest.along * gravity.dot(rest.along);
            let low_next = low + (self.low[0] - self.low[1]) * keep + along_rest + kick;
            self.top = [top_next, self.top[0]];
            self.low = [low_next, self.low[0]];
            self.shift = shift;
            self.hold(shape, belt, &rest, pull, aft_most);
            for _ in 0..CONTACT_PASSES {
                self.push_out(shape, &capsules, h);
                self.hold(shape, belt, &rest, 0.0, aft_most);
            }
        }
        self.pelvis = at.pelvis;
        self.capsules.clone_from(&at.around.capsules);
        self.rest = at.rest;
        self.ms = at.ms;
        self.pose()
    }

    /// The loop, the rod's length, the pull toward rest (`pull`, a share)
    /// and the cone about `rest`.
    fn hold(&mut self, shape: &HiltStowShape, belt: Vec3, rest: &Pose, pull: f32, aft_most: f32) {
        let pose = self.pose();
        let anchor = belt + pose.out * shape.collar_radius;
        let from = self.top[0] - anchor;
        if from.length() > LOOP_LENGTH {
            self.top[0] = anchor + from.normalize() * LOOP_LENGTH;
        }
        // The pull moves the point and where it was alike, so it gives the
        // hilt no speed: a spring would make it shake.
        let rest_low = rest.top + rest.along * shape.percussion;
        let toward = (rest_low - self.low[0]) * pull;
        self.low = self.low.map(|at| at + toward);
        let along = (self.low[0] - self.top[0])
            .try_normalize()
            .unwrap_or(rest.along);
        let along = in_cone(along, rest, aft_most);
        self.low[0] = self.top[0] + along * shape.percussion;
    }

    /// Pushes the hilt out of every capsule it is closer to than its radius
    /// and `CONTACT_MARGIN`. A pushed point loses its speed into the
    /// capsule, and its speed along the capsule is slowed (`FRICTION`).
    fn push_out(&mut self, shape: &HiltStowShape, capsules: &[Tapered], h: f32) {
        let need = shape.radius + CONTACT_MARGIN;
        for capsule in capsules {
            let pose = self.pose();
            let (from, to) = pose.ends(shape);
            let near = closest_between_tapered(from, to, capsule);
            if near.distance >= need {
                continue;
            }
            let depth = need - near.distance;
            // How far below the loop the hilt touches.
            let below = near.t * shape.length - shape.d_above;
            let point = if below > LEVER_FROM * shape.percussion {
                let lever = (shape.percussion / below).min(LEVER_MOST);
                (&mut self.low, depth * lever)
            } else {
                (&mut self.top, depth)
            };
            let (at, by) = point;
            let before = at[0];
            let after = before + near.normal * by;
            let speed = before - at[1];
            let into = speed.dot(near.normal);
            let along = speed - near.normal * into;
            let kept = near.normal * into.max(0.0) + along * (-FRICTION * h).exp();
            *at = [after, after - kept];
        }
    }
}

/// `along` kept within the cone about `rest`'s axis: `CONE_FORE` forward,
/// `aft_most` back, `CONE_OUT` outward and `CONE_IN` inward.
fn in_cone(along: Vec3, rest: &Pose, aft_most: f32) -> Vec3 {
    let axis = rest.along;
    let out = rest.out;
    let forward = axis.cross(out).try_normalize().unwrap_or(Vec3::Y);
    // `forward` is the way the hilt's lower end swings when it swings
    // forward: square to the axis and to the way out.
    let forward = if forward.dot(Vec3::Y) < 0.0 {
        -forward
    } else {
        forward
    };
    let down = along.dot(axis).max(1e-3);
    let fore = along.dot(forward).atan2(down).to_degrees();
    let outward = along.dot(out).atan2(down).to_degrees();
    let fore = fore.clamp(-aft_most, CONE_FORE);
    let outward = outward.clamp(-CONE_IN, CONE_OUT);
    (axis + forward * fore.to_radians().tan() + out * outward.to_radians().tan())
        .try_normalize()
        .unwrap_or(axis)
}

/// The hip frame's move within each of `steps` steps of `h` seconds, from
/// `was` to `now` (its place and turn in the world), each step's share
/// held to `PELVIS_SPEED_MOST` and `PELVIS_TURN_MOST`.
fn step_shift(was: (Vec3, Quat), now: (Vec3, Quat), steps: u32, h: f32) -> Shift {
    let inverse = now.1.inverse();
    let turn = inverse * was.1;
    let by = inverse * (was.0 - now.0);
    let share = 1.0 / steps as f32;
    let turn = Quat::IDENTITY.slerp(turn, share);
    let (axis, angle) = turn.to_axis_angle();
    let angle = angle.min((PELVIS_TURN_MOST * h).to_radians());
    Shift {
        turn: Quat::from_axis_angle(axis, angle),
        by: (by * share).clamp_length_max(PELVIS_SPEED_MOST * h),
    }
}
