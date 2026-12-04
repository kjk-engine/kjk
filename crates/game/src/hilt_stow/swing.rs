//! A hilt swinging on its belt loop: a rigid rod that turns about the
//! loop's end, stepped 240 times a second in the hip frame (`Swing`). Its
//! resting pose (`hang::rest_pose`) is where it starts, what it swings
//! back toward, and the middle of the cone it may swing in.
//!
//! The rod's state is its direction and how fast that turns. The loop's
//! end stays at its resting place. An earlier version let the loop's end
//! move within the loop's slack as a second free point; it rattled there
//! by 2 cm a frame, and each rattle gave the rod speed, which drove the
//! hilt against its cone's limits on every stride of a walk.

use bevy::prelude::*;

use super::hang::{Around, CONTACT_MARGIN, LEVER_LEAST, Pose, frame};
use super::{HiltKind, HiltStowShape, HipRig, Tapered, closest_between_tapered};

/// The swing is stepped at most this many times a second, in steps of one
/// length within a frame.
const STEPS_A_SECOND: f32 = 240.0;

/// A frame is stepped in at least one and at most this many steps.
const MOST_STEPS: u32 = 8;

/// Gravity's pull (metres a second, a second). It pulls the hilt toward
/// its resting axis, so the hilt swings as fast as a rod of its length
/// would.
const GRAVITY: f32 = 9.81;

/// How fast the swing dies away, as a part of the damping that would
/// stop it without one swing past rest (1 is that damping). The left
/// hip's is `LEFT_DAMPING` times this, so that two hilts worn together
/// do not swing in step.
const DAMPING: f32 = 0.85;
const LEFT_DAMPING: f32 = 1.04;

/// How much of the belt's change of speed the hilt feels. The rest moves
/// the hilt with the belt, as the leg it lies against and the loop's
/// stiffness do.
const INERTIA: f32 = 0.22;

/// The greatest change of speed of the belt the hilt feels (metres a
/// second, a second): a landing's, not a teleport's.
const ACCEL_MOST: f32 = 30.0;

/// Over how long (seconds) the belt's change of speed is averaged, so one
/// uneven frame does not jolt the hilt.
const ACCEL_SMOOTH: f32 = 0.06;

/// How far (degrees) the hilt may swing from its resting pose: forward,
/// back (a double-bladed hilt farther back), outward and inward.
const CONE_FORE: f32 = 25.0;
const CONE_AFT: f32 = 25.0;
const CONE_AFT_DOUBLE: f32 = 45.0;
const CONE_OUT: f32 = 25.0;
const CONE_IN: f32 = 4.0;

/// From this part of each limit on, the hilt is pushed back toward rest,
/// harder the farther it goes (`SOFT_PUSH` times gravity's pull for each
/// radian past it). It slows before the limit and does not stop dead on
/// it.
const SOFT_FROM: f32 = 0.5;
const SOFT_PUSH: f32 = 6.0;

/// How fast a hilt sliding along the body slows (a part of its speed a
/// second, as `e` to the minus this).
const FRICTION: f32 = 12.0;

/// How far (metres) into its margin the hilt may lie against the body
/// before it is pushed out. Its resting pose just touches the leg, and
/// with no such give the hilt would tremble there.
const CONTACT_GIVE: f32 = 0.0005;

/// A hilt swung farther than this (degrees) from its resting pose is not
/// pushed farther from it by the body. A kick can leave the hilt on the
/// wrong side of the leg. The leg would then keep pushing it away from
/// its resting place, and it would stay there, nearly level. Left alone
/// by the leg, it swings back through the leg to its resting side.
const TRAPPED_FROM: f32 = 15.0;

/// How many times a step pushes the hilt out of the body.
const CONTACT_PASSES: usize = 2;

/// The speed (metres a second) the hilt's lower part is given back and
/// down when the hilt is put on the belt, so it settles against the leg.
const SETTLE_SPEED: f32 = 0.20;

/// A hilt state older than this (seconds) is not stepped on but started
/// again at rest: the body was not drawn in between.
const GAP_MOST: f32 = 0.25;

/// A pelvis that moved farther than this (metres) in one frame was
/// placed somewhere else: the hilt starts again at rest.
const JUMP_MOST: f32 = 5.0;

/// A pelvis that turned farther than this (degrees) in one frame was
/// snapped to a new facing (a dialogue turn or a cutscene cut): the hilt
/// starts again at rest instead of twitching from the snap.
const TURN_MOST: f32 = 45.0;

/// A hilt's swing on its loop, in the hip frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Swing {
    /// The way along the hilt from its upper end to its lower (unit
    /// length), and how fast that turns (a second, square to it).
    along: Vec3,
    turning: Vec3,
    /// The hip frame in the world (Bevy's space) when last stepped.
    pelvis: (Vec3, Quat),
    /// The belt loop in the world as last given, when (view ms), and its
    /// speed then (metres a second), once two places are known.
    belt: (Vec3, f64),
    belt_speed: Option<Vec3>,
    /// The belt's change of speed (metres a second, a second) in the hip
    /// frame, averaged over `ACCEL_SMOOTH`.
    accel: Vec3,
    /// The capsules and resting pose of the last frame, to step between.
    capsules: Vec<Tapered>,
    rest: Pose,
    /// When it was last stepped (view ms).
    ms: f64,
}

/// What a swing is stepped with: the hilt, its body and side, the body
/// around it now, its resting pose now, the hip frame in the world (Bevy's
/// space) at `pelvis_ms`, and the way down in the hip frame.
pub struct Moment<'a> {
    pub shape: &'a HiltStowShape,
    pub rig: &'a HipRig,
    pub side: usize,
    pub around: &'a Around,
    pub rest: Pose,
    pub pelvis: (Vec3, Quat),
    /// When `pelvis` was so (view ms). The game reads the pelvis as it was
    /// drawn the frame before, so this is that frame's time. Paired with
    /// this frame's time instead, an uneven frame would look like a jolt.
    pub pelvis_ms: f64,
    pub gravity: Vec3,
    /// View ms.
    pub ms: f64,
}

/// `v` less its part along `along` (unit length).
fn square_to(v: Vec3, along: Vec3) -> Vec3 {
    v - along * v.dot(along)
}

impl Swing {
    /// A swing at rest at `at`'s resting pose, settling against the leg
    /// when `settle` (a hilt just put on the belt).
    pub fn new(at: &Moment, settle: bool) -> Swing {
        let along = at.rest.along;
        let turning = if settle {
            let (forward, _) = frame(at.rig, at.side, at.around.down);
            let way = square_to(at.around.down - forward, along)
                .try_normalize()
                .unwrap_or(Vec3::ZERO);
            way * SETTLE_SPEED / at.shape.percussion.max(LEVER_LEAST)
        } else {
            Vec3::ZERO
        };
        Swing {
            along,
            turning,
            pelvis: at.pelvis,
            belt: (belt_in_world(at), at.pelvis_ms),
            belt_speed: None,
            accel: Vec3::ZERO,
            capsules: at.around.capsules.clone(),
            rest: at.rest,
            ms: at.ms,
        }
    }

    /// When it was last stepped (view ms).
    pub fn ms(&self) -> f64 {
        self.ms
    }

    /// Whether the swing must start again at rest for `at`: too long since
    /// it was last stepped, time gone back, or the pelvis jumped or snapped.
    pub fn stale(&self, at: &Moment) -> bool {
        let seconds = ((at.ms - self.ms) / 1000.0) as f32;
        !(0.0..=GAP_MOST).contains(&seconds)
            || self.pelvis.0.distance(at.pelvis.0) > JUMP_MOST
            || self.pelvis.1.angle_between(at.pelvis.1).to_degrees() > TURN_MOST
            || self.capsules.len() != at.around.capsules.len()
    }

    /// Where the hilt hangs now.
    pub fn pose(&self) -> Pose {
        self.posed(&self.rest)
    }

    /// The hilt along its own way, its loop's end where `rest` has it.
    fn posed(&self, rest: &Pose) -> Pose {
        Pose::about(rest.top, self.along, rest.out)
    }

    /// Takes in the belt's place at `at` and averages its change of speed
    /// into `accel`.
    fn feel(&mut self, at: &Moment) {
        let place = belt_in_world(at);
        let seconds = ((at.pelvis_ms - self.belt.1) / 1000.0) as f32;
        if seconds <= 1e-4 {
            return;
        }
        let speed = (place - self.belt.0) / seconds;
        if let Some(was) = self.belt_speed {
            let felt =
                (at.pelvis.1.inverse() * ((speed - was) / seconds)).clamp_length_max(ACCEL_MOST);
            let share = 1.0 - (-seconds / ACCEL_SMOOTH).exp();
            self.accel = self.accel.lerp(felt, share);
        }
        self.belt = (place, at.pelvis_ms);
        self.belt_speed = Some(speed);
    }

    /// Steps the swing on to `at` and says where the hilt hangs. Paused
    /// (no time gone by), it stays where it is.
    pub fn step(&mut self, at: &Moment) -> Pose {
        let dt = ((at.ms - self.ms) / 1000.0) as f32;
        if dt <= 0.0 {
            return self.pose();
        }
        self.feel(at);
        let steps = ((dt * STEPS_A_SECOND).ceil() as u32).clamp(1, MOST_STEPS);
        let h = dt / steps as f32;
        let shape = at.shape;
        let length = shape.percussion.max(LEVER_LEAST);
        // The rod's own swing a second (radians), and the damping that
        // would just stop it without a swing past rest.
        let rate = (GRAVITY / length).sqrt();
        let damping = 2.0 * rate * DAMPING * if at.side == 1 { LEFT_DAMPING } else { 1.0 };
        let keep = (-damping * h).exp();
        let aft_most = if shape.kind == HiltKind::Double {
            CONE_AFT_DOUBLE
        } else {
            CONE_AFT
        };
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
            let cone = Cone::about(&rest, aft_most);
            // Gravity pulls the hilt toward its resting axis, so the
            // resting pose is where it comes to rest. The belt's change of
            // speed leaves the hilt behind in part (`INERTIA`).
            let pull = (rest.along * GRAVITY - self.accel * INERTIA) / length
                + cone.soft_push(self.along) * (GRAVITY / length);
            self.turning = square_to(self.turning + pull * h, self.along) * keep;
            self.along = (self.along + self.turning * h)
                .try_normalize()
                .unwrap_or(rest.along);
            self.turning = square_to(self.turning, self.along);
            self.keep_in(&cone);
            for _ in 0..CONTACT_PASSES {
                self.push_out(shape, &rest, &capsules, h);
                self.keep_in(&cone);
            }
        }
        self.pelvis = at.pelvis;
        self.capsules.clone_from(&at.around.capsules);
        self.rest = at.rest;
        self.ms = at.ms;
        self.pose()
    }

    /// Keeps the hilt within `cone`. At a limit it loses its speed past
    /// the limit.
    fn keep_in(&mut self, cone: &Cone) {
        let (along, stopped) = cone.kept(self.along);
        self.along = along;
        for way in stopped.into_iter().flatten() {
            let past = self.turning.dot(way);
            if past > 0.0 {
                self.turning -= way * past;
            }
        }
        self.turning = square_to(self.turning, self.along);
    }

    /// Turns the hilt out of every capsule it is closer to than its radius
    /// and `CONTACT_MARGIN`. A pushed hilt loses its speed into the
    /// capsule, and its speed along the capsule is slowed (`FRICTION`).
    fn push_out(&mut self, shape: &HiltStowShape, rest: &Pose, capsules: &[Tapered], h: f32) {
        let need = shape.radius + CONTACT_MARGIN - CONTACT_GIVE;
        for capsule in capsules {
            for part in 0..2 {
                let pose = self.posed(rest);
                let Some((from, to, side)) = pose.levers(shape)[part] else {
                    continue;
                };
                let near = closest_between_tapered(from, to, capsule);
                if near.distance >= need {
                    continue;
                }
                let Some(way) = square_to(near.normal, self.along).try_normalize() else {
                    continue;
                };
                // A contact below the loop turns `along` the way it is
                // pushed. One above the loop pushes the upper end out, which
                // turns `along` the other way.
                let push = way * side;
                let home = square_to(rest.along - self.along, self.along);
                let off = self.along.angle_between(rest.along).to_degrees();
                if off > TRAPPED_FROM && push.dot(home) < 0.0 {
                    continue;
                }
                let lever = near.point.distance(pose.top);
                self.along = (self.along + push * ((need - near.distance) / lever))
                    .try_normalize()
                    .unwrap_or(self.along);
                let turning = square_to(self.turning, self.along);
                let into = turning.dot(push);
                let slide = turning - push * into;
                self.turning = push * into.max(0.0) + slide * (-FRICTION * h).exp();
            }
        }
    }
}

/// Where the belt loop of `at`'s hilt is in the world (Bevy's space).
fn belt_in_world(at: &Moment) -> Vec3 {
    at.pelvis.0 + at.pelvis.1 * super::fit::of(at.rig, at.shape, at.side).belt
}

/// The cone a hilt may swing in about its resting axis: the axis, the ways
/// forward and outward square to it, and how far (degrees) it may swing
/// forward, back, outward and inward.
struct Cone {
    axis: Vec3,
    forward: Vec3,
    out: Vec3,
    most: [f32; 4],
}

impl Cone {
    fn about(rest: &Pose, aft_most: f32) -> Cone {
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
        Cone {
            axis,
            forward,
            out,
            most: [CONE_FORE, aft_most, CONE_OUT, CONE_IN],
        }
    }

    /// How far `along` has swung forward and outward (degrees).
    fn swung(&self, along: Vec3) -> (f32, f32) {
        let down = along.dot(self.axis).max(1e-3);
        (
            along.dot(self.forward).atan2(down).to_degrees(),
            along.dot(self.out).atan2(down).to_degrees(),
        )
    }

    /// The push back toward rest on a hilt past `SOFT_FROM` of a limit:
    /// `SOFT_PUSH` for each radian past it, toward the axis.
    fn soft_push(&self, along: Vec3) -> Vec3 {
        let (fore, outward) = self.swung(along);
        let [fore_most, aft_most, out_most, in_most] = self.most;
        let past = |angle: f32, most: f32, least: f32| {
            let over = (angle - most * SOFT_FROM).max(0.0) - (-angle - least * SOFT_FROM).max(0.0);
            -over.to_radians() * SOFT_PUSH
        };
        self.forward * past(fore, fore_most, aft_most) + self.out * past(outward, out_most, in_most)
    }

    /// `along` kept within the limits, and the ways it was stopped going
    /// (forward or back, outward or inward).
    fn kept(&self, along: Vec3) -> (Vec3, [Option<Vec3>; 2]) {
        let (fore, outward) = self.swung(along);
        let [fore_most, aft_most, out_most, in_most] = self.most;
        let held = [
            (fore, fore.clamp(-aft_most, fore_most), self.forward),
            (outward, outward.clamp(-in_most, out_most), self.out),
        ];
        if held.iter().all(|&(was, now, _)| was == now) {
            return (along, [None, None]);
        }
        let kept = (self.axis
            + self.forward * held[0].1.to_radians().tan()
            + self.out * held[1].1.to_radians().tan())
        .try_normalize()
        .unwrap_or(self.axis);
        let stopped =
            held.map(|(was, now, way)| (was != now).then_some(way * (was - now).signum()));
        (kept, stopped)
    }
}
