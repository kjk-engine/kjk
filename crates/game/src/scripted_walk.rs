//! A walk to a place by the commands of a run (`ui walk to X Y`).
//!
//! The walk pushes the left stick in each frame towards the place, so it does not matter where the
//! character stood before, how the camera turns, or what pushes the character off its way.

use bevy::prelude::*;

/// The character is there when it is so close to the place, in metres.
const THERE_M: f32 = 0.4;
/// With each step to the side the place gets larger by this many metres, because somebody can stand on
/// it, and this is the largest that it gets.
const THERE_LARGER_M: f32 = 0.3;
const THERE_LARGEST_M: f32 = 1.5;
/// The character walks slowly from here on, in metres. The picture is behind the world of a server,
/// so a character that runs would go too far.
const SLOW_FROM_M: f32 = 1.3;
/// How far the stick is pushed for a slow step.
const SLOW: f32 = 0.45;
/// The character steps aside when it has not come closer by this many metres in this many seconds.
const CLOSER_M: f32 = 0.2;
const STUCK_AFTER_S: f32 = 1.0;
/// Which way the character steps aside, in degrees from the way to the place. It also goes back a
/// little.
const ASIDE_DEG: f32 = 110.0;
/// How long the first step to the side is, how much longer each one after it is, and how long the
/// longest one is, in seconds.
const ASIDE_S: f32 = 0.6;
const ASIDE_LONGER_S: f32 = 0.3;
const ASIDE_LONGEST_S: f32 = 2.5;
/// A character that is this far away from its place in the frame before is in another cell, in metres.
const JUMP_M: f32 = 3.0;
/// The character goes on for this long behind the doorway into another cell, in seconds.
const BEHIND_DOORWAY_S: f32 = 0.5;

/// What the walk knows in one frame.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Step {
    /// Where the character stands, in metres.
    pub(crate) at: Vec2,
    /// A number that changes when the character goes into another cell.
    pub(crate) scene: (u32, u64),
    /// Which way the camera looks, in degrees.
    pub(crate) camera_deg: f32,
    pub(crate) seconds: f32,
}

/// How the player moves in one frame of a walk.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Push {
    /// The left stick, with x to the right and y forward.
    pub(crate) stick: Vec2,
    /// The view turns to this direction in the first frame, in degrees.
    pub(crate) faces_deg: Option<f32>,
}

/// A walk of the player's character to a place.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Walk {
    to: Vec2,
    before: Option<(Vec2, (u32, u64))>,
    stick: Vec2,
    left_m: f32,
    /// The smallest distance until now, and for how long there was no smaller one.
    closest: (f32, f32),
    /// How long the step to the side still takes.
    aside_s: f32,
    asides: u32,
    /// How long the character still goes on in the other cell.
    behind_s: Option<f32>,
    is_over: bool,
}

impl Walk {
    pub(crate) fn to(to: Vec2) -> Self {
        Self {
            to,
            before: None,
            stick: Vec2::ZERO,
            left_m: f32::INFINITY,
            closest: (f32::INFINITY, 0.0),
            aside_s: 0.0,
            asides: 0,
            behind_s: None,
            is_over: false,
        }
    }

    /// One frame of the walk.
    pub(crate) fn step(&mut self, now: Step) -> Push {
        if self.is_over {
            return Push::default();
        }
        let is_elsewhere = self
            .before
            .is_some_and(|(at, scene)| scene != now.scene || at.distance(now.at) > JUMP_M);
        if is_elsewhere && self.behind_s.is_none() {
            self.behind_s = Some(BEHIND_DOORWAY_S);
        }
        let is_first = self.before.is_none();
        self.before = Some((now.at, now.scene));
        // The place is in the cell that the character has left, so there is no way to it any more.
        // The camera turned with the character, and the same push leads on through the doorway.
        if let Some(left_s) = &mut self.behind_s {
            *left_s -= now.seconds;
            self.is_over = *left_s <= 0.0;
            return self.pushes(None);
        }
        let way = self.to - now.at;
        self.left_m = way.length();
        let there = (THERE_M + THERE_LARGER_M * self.asides as f32).min(THERE_LARGEST_M);
        if self.left_m <= there {
            self.is_over = true;
            return Push::default();
        }
        if self.aside_s > 0.0 {
            self.aside_s -= now.seconds;
            self.closest = (self.left_m, 0.0);
        } else if self.left_m < self.closest.0 - CLOSER_M {
            self.closest = (self.left_m, 0.0);
        } else {
            self.closest.1 += now.seconds;
            if self.closest.1 > STUCK_AFTER_S {
                self.aside_s = (ASIDE_S + ASIDE_LONGER_S * self.asides as f32).min(ASIDE_LONGEST_S);
                self.asides += 1;
            }
        }
        let straight = way.y.atan2(way.x).to_degrees();
        let aside = match (self.aside_s > 0.0, self.asides % 2) {
            (false, _) => 0.0,
            (true, 0) => -ASIDE_DEG,
            (true, _) => ASIDE_DEG,
        };
        let is_slow = aside == 0.0 && self.left_m < SLOW_FROM_M;
        let far = if is_slow { SLOW } else { 1.0 };
        // The angle to the right of the camera.
        let right = (now.camera_deg - straight - aside).to_radians();
        self.stick = far * Vec2::new(right.sin(), right.cos());
        self.pushes(is_first.then_some(straight))
    }

    fn pushes(&self, faces_deg: Option<f32>) -> Push {
        let stick = if self.is_over { Vec2::ZERO } else { self.stick };
        Push { stick, faces_deg }
    }

    /// What a dump says about the walk (`/walks_to`).
    pub(crate) fn facts(&self) -> serde_json::Value {
        serde_json::json!({
            "to": self.to.to_array(),
            "left_m": self.left_m.is_finite().then_some(self.left_m),
            "asides": self.asides,
            "another_cell": self.behind_s.is_some(),
            "over": self.is_over,
        })
    }
}

/// Checks of the walk with a point that moves as the stick says.
#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    use sim::probe::check;

    const FRAME_S: f32 = 1.0 / 60.0;
    const RUNS_M_S: f32 = 5.0;
    const LONGEST_S: f32 = 30.0;
    /// The camera turns behind the character this fast, in degrees per second.
    const CAMERA_DEG_S: f32 = 90.0;

    /// Walks from `from` to `to`. `moves` says where the character comes to from a place and with a
    /// step, and in which scene that is. The result is the walk, the last place and the time.
    fn walked(
        [from, to]: [Vec2; 2],
        mut camera_deg: f32,
        moves: impl Fn(Vec2, Vec2) -> (Vec2, u32),
    ) -> (Walk, Vec2, f32) {
        let (mut walk, mut at, mut scene, mut seconds) = (Walk::to(to), from, 0, 0.0);
        while !walk.is_over && seconds < LONGEST_S {
            let push = walk.step(Step {
                at,
                scene: (scene, 0),
                camera_deg,
                seconds: FRAME_S,
            });
            let ahead = Vec2::from_angle(camera_deg.to_radians());
            let step = ahead * push.stick.y - ahead.perp() * push.stick.x;
            let before = scene;
            (at, scene) = moves(at, step * RUNS_M_S * FRAME_S);
            scene = scene.max(before);
            let turn = push.stick.x.clamp(-1.0, 1.0) * CAMERA_DEG_S * FRAME_S;
            camera_deg = push.faces_deg.unwrap_or(camera_deg - turn);
            seconds += FRAME_S;
        }
        (walk, at, seconds)
    }

    let free = |at: Vec2, step: Vec2| (at + step, 0);
    let from = Vec2::new(12.8, 6.2);
    let to = Vec2::new(3.0, 7.0);

    let straight = {
        let ends = [0.0, 90.0, 200.0, -75.0].map(|camera_deg| {
            let (walk, at, seconds) = walked([from, to], camera_deg, free);
            (walk.is_over, walk.asides, at.distance(to), seconds)
        });
        let is_good = |(is_over, asides, off, seconds): &(bool, u32, f32, f32)| {
            *is_over && *asides == 0 && *off <= THERE_M && *seconds < 5.0
        };
        check(
            ends.iter().all(is_good),
            format!("over, steps to the side, metres from the place, seconds: {ends:.2?}"),
        )
    };
    let around = {
        // Somebody stands in the way. The character stops there and does not slide past.
        let guard = Vec2::new(8.0, 6.6);
        let blocked = |at: Vec2, step: Vec2| match (at + step).distance(guard) < 0.9 {
            true => (at, 0),
            false => (at + step, 0),
        };
        let (walk, at, seconds) = walked([from, to], 180.0, blocked);
        check(
            walk.is_over && walk.asides > 0 && at.distance(to) <= THERE_LARGEST_M,
            format!(
                "after {} steps to the side and {seconds:.1} s it is {:.2} m from the place",
                walk.asides,
                at.distance(to)
            ),
        )
    };
    let taken = {
        // Somebody stands on the place itself.
        let taken = |at: Vec2, step: Vec2| match (at + step).distance(to) < 0.9 {
            true => (at, 0),
            false => (at + step, 0),
        };
        let (walk, at, seconds) = walked([from, to], 180.0, taken);
        check(
            walk.is_over && at.distance(to) <= THERE_LARGEST_M,
            format!(
                "it ends after {seconds:.1} s and {:.2} m from the place",
                at.distance(to)
            ),
        )
    };
    let through = {
        // The doorway is at 5 m on the first axis. The numbers behind it are those of another cell.
        let doorway = |at: Vec2, step: Vec2| match at.x > 0.0 && (at + step).x < 5.0 {
            true => (at + step - Vec2::new(1_000.0, 0.0), 1),
            false => (at + step, 0),
        };
        let (walk, at, _) = walked([from, to], 180.0, doorway);
        let behind = 5.0 - (at.x + 1_000.0);
        check(
            walk.is_over && walk.asides == 0 && (1.0..4.0).contains(&behind),
            format!("the walk ends {behind:.1} m behind the doorway"),
        )
    };
    vec![
        (
            "a script's walk ends at its place, wherever the camera looks",
            straight,
        ),
        ("a script's walk goes around somebody in the way", around),
        (
            "a script's walk ends beside somebody who stands on its place",
            taken,
        ),
        (
            "a script's walk ends behind a doorway into another cell",
            through,
        ),
    ]
}
