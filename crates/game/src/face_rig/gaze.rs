//! Where a face looks: how far each eye turns to a point, and the small
//! movements of the head that go with it.

use bevy::math::{Quat, Vec3};

/// What the eyes rest on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Look {
    /// The camera, so the face looks at whoever sees the picture.
    Viewer,
    /// A point of the world (metres).
    Point(Vec3),
}

/// The line of sight lies this far (degrees) on the nose's side of the
/// middle of the pupil. So the pupils of a person who looks at you point
/// slightly outwards, and eyes that aim them straight at you look crossed.
/// With this angle the pupils lie between the corners of the eyes as they do
/// on average in films of 44 people who speak to the camera.
pub const OUTWARDS_DEG: f32 = 5.0;
/// The eyes follow a point up to the first angle (degrees) off the head's
/// front, and give it up at the second.
const GIVES_UP_DEG: (f32, f32) = (38.0, 58.0);
/// The head leaves this much (degrees) of the way to the eyes when it follows.
const EYES_ALONE_DEG: f32 = 6.0;
/// The most (degrees) that the head turns by itself to the side, and up or
/// down.
const HEAD_MOST_DEG: (f32, f32) = (40.0, 20.0);
/// How fast the head comes to a new pose. It gets there in about 4 divided by
/// this (seconds).
const HEAD_PACE: f32 = 6.0;

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A node's own directions, in the space of its parent.
#[derive(Debug, Clone, Copy)]
pub struct Axes {
    pub up: Vec3,
    pub right: Vec3,
}

impl Axes {
    /// How far (degrees: to the character's left, and up) `to` lies off the
    /// front.
    pub fn angles(&self, to: Vec3) -> [f32; 2] {
        let to = to.normalize_or(self.front());
        let side = (-to.dot(self.right)).atan2(to.dot(self.front()));
        let up = to.dot(self.up).clamp(-1.0, 1.0).asin();
        [side.to_degrees(), up.to_degrees()]
    }

    pub fn front(&self) -> Vec3 {
        self.up.cross(self.right)
    }

    /// The turn to the left and up (degrees), with a tilt to the left ear.
    pub fn turn(&self, [side, up, tilt]: [f32; 3]) -> Quat {
        Quat::from_axis_angle(self.up, side.to_radians())
            * Quat::from_axis_angle(self.right, up.to_radians())
            * Quat::from_axis_angle(self.front(), -tilt.to_radians())
    }
}

/// How far each eye turns to what the face looks at.
#[derive(Debug, Clone, Copy, Default)]
pub struct Eyes {
    /// The turns when the face last changed what it looks at.
    from: [[f32; 2]; 2],
    pub now: [[f32; 2]; 2],
    /// The seconds since then.
    age: f32,
}

impl Eyes {
    /// The face looks at something else from now on.
    pub fn change(&mut self) {
        self.from = self.now;
        self.age = 0.0;
    }

    pub fn advance(&mut self, seconds: f32) {
        self.age = (self.age + seconds.max(0.0)).min(1e6);
    }

    /// Turns the eyes to `to`: how far each eye would have to turn (degrees:
    /// to the left, and up), or None to look straight ahead. `reach` is how
    /// far each eye goes to the left, right, up and down.
    pub fn aim(&mut self, to: Option<[[f32; 2]; 2]>, reach: [[f32; 4]; 2]) {
        let to = to.map_or([[0.0; 2]; 2], |to| {
            let off = 0.5 * ((to[0][0] + to[1][0]).hypot(to[0][1] + to[1][1]));
            let keeps = 1.0 - smooth((off - GIVES_UP_DEG.0) / (GIVES_UP_DEG.1 - GIVES_UP_DEG.0));
            std::array::from_fn(|eye| {
                let outwards = if eye == 0 {
                    OUTWARDS_DEG
                } else {
                    -OUTWARDS_DEG
                };
                let [left, right, up, down] = reach[eye].map(|most| 0.9 * most);
                [
                    ((to[eye][0] + outwards) * keeps).clamp(-right, left),
                    (to[eye][1] * keeps).clamp(-down, up),
                ]
            })
        });
        // The eyes jump to another point, and a longer way takes longer.
        let way = (to[0][0] - self.from[0][0]).hypot(to[0][1] - self.from[0][1]);
        let along = smooth(self.age / (0.03 + 0.0024 * way));
        self.now = std::array::from_fn(|eye| {
            std::array::from_fn(|axis| {
                let from = self.from[eye][axis];
                from + (to[eye][axis] - from) * along
            })
        });
    }
}

/// The turn (degrees) that the head follows a point with which lies `off` its
/// front. `share` is how much of the way it goes.
pub fn head_follows(off: [f32; 2], share: f32) -> [f32; 2] {
    let far = off[0].hypot(off[1]);
    if far <= EYES_ALONE_DEG || share <= 0.0 {
        return [0.0; 2];
    }
    let part = share.min(1.0) * (1.0 - EYES_ALONE_DEG / far);
    [
        (off[0] * part).clamp(-HEAD_MOST_DEG.0, HEAD_MOST_DEG.0),
        (off[1] * part).clamp(-HEAD_MOST_DEG.1, HEAD_MOST_DEG.1),
    ]
}

/// The head's own pose (degrees: to the left, up, and tilted to the left
/// ear). It moves like a weight on a damped spring, so it starts and stops
/// softly.
#[derive(Debug, Clone, Copy, Default)]
pub struct HeadPose {
    pub now: [f32; 3],
    speed: [f32; 3],
}

impl HeadPose {
    pub fn advance(&mut self, to: [f32; 3], seconds: f32) {
        if !(seconds.is_finite() && seconds > 0.0) {
            return;
        }
        let fades = (-HEAD_PACE * seconds).exp();
        for ((now, speed), to) in self.now.iter_mut().zip(&mut self.speed).zip(to) {
            let off = *now - to;
            let push = *speed + HEAD_PACE * off;
            *now = to + (off + push * seconds) * fades;
            *speed = (push - HEAD_PACE * (off + push * seconds)) * fades;
        }
    }
}
