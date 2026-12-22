//! How a ship really flies along the points of a lane (`traffic`): straight
//! legs, joined by turns that are as wide as the speed asks for. The points
//! are the corners of the plan, so a ship passes inside each of them.

use bevy::math::{Mat3, Quat, Vec3};

const GRAVITY: f32 = 9.81;
/// How long a ship takes to roll into a turn, in seconds to each side.
const ROLL_S: f32 = 2.5;

/// A leg or a turn.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Part {
    /// How far along the path it starts, and how long it is, in metres.
    from: f32,
    length: f32,
    start: Vec3,
    way: Vec3,
    /// The way to the turn's middle and its radius, or none for a leg.
    turn: Option<(Vec3, f32)>,
}

/// A corner whose turn does not fit between its neighbours.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tight {
    /// The point's place in the lane, from 0.
    pub point: usize,
    /// The radius the speed asks for and the one that fits, in metres.
    pub wanted_m: f32,
    pub got_m: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Flight {
    parts: Vec<Part>,
    length: f32,
    speed: f32,
    end_speed: f32,
    pub tight: Vec<Tight>,
}

/// A ship's place on its flight.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flown {
    pub at: Vec3,
    pub turn: Quat,
    /// How far along the path it is, in metres.
    pub along: f32,
}

impl Flight {
    /// The flight over `points` from `speed` to `end_speed` (metres a second),
    /// banked `bank` at most (radians). The points of a `closed` one end where
    /// they start.
    pub fn new(points: &[Vec3], (speed, end_speed): (f32, f32), bank: f32, closed: bool) -> Flight {
        // A closed path starts in the middle of a leg, so that its first
        // point is a turn like the others.
        let middle = 0.5 * (points[0] + points[1]);
        let corners: Vec<Vec3> = if closed {
            let mut all = vec![middle];
            all.extend(&points[1..]);
            all.push(middle);
            all
        } else {
            points.to_vec()
        };
        let rough: f32 = corners.windows(2).map(|p| p[0].distance(p[1])).sum();
        let mut flight = Flight {
            parts: Vec::new(),
            length: 0.0,
            speed,
            end_speed,
            tight: Vec::new(),
        };
        let mut at = corners[0];
        let mut gone = 0.0;
        for index in 1..corners.len() {
            let corner = corners[index];
            let before = corner - corners[index - 1];
            gone += before.length();
            let way = before.normalize_or(Vec3::Y);
            let Some(next) = corners.get(index + 1) else {
                flight.leg(at, corner);
                break;
            };
            let after = *next - corner;
            let next_way = after.normalize_or(way);
            let angle = way.angle_between(next_way);
            if angle < 1e-3 {
                flight.leg(at, corner);
                at = corner;
                continue;
            }
            // A ship cannot turn right back on the spot.
            let half = (0.5 * angle).min(1.48).tan();
            // The square of the speed changes evenly over the distance.
            let squared = |gone: f32| {
                let part = (gone / rough.max(1.0)).clamp(0.0, 1.0);
                speed * speed + (end_speed * end_speed - speed * speed) * part
            };
            let radius_at = |gone: f32| squared(gone) / (GRAVITY * bank.tan());
            // The turn starts before the corner and ends after it.
            let reach = radius_at(gone) * half;
            let wanted = radius_at(gone - reach).max(radius_at(gone + reach));
            // A turn may take half of the legs beside it, or all of a leg at
            // an end of the path.
            let room = |leg: f32, whole: bool| if whole { leg } else { 0.5 * leg };
            let most = room(before.length(), index == 1)
                .min(room(after.length(), index + 2 == corners.len()))
                * 0.98;
            let radius = wanted.min(most / half);
            if radius < 0.98 * wanted {
                flight.tight.push(Tight {
                    point: if closed {
                        index % (points.len() - 1)
                    } else {
                        index
                    },
                    wanted_m: wanted,
                    got_m: radius,
                });
            }
            let cut = radius * half;
            let begin = corner - way * cut;
            flight.leg(at, begin);
            let toward = (next_way - way * way.dot(next_way)).normalize_or_zero();
            flight.push(Part {
                from: 0.0,
                length: radius * angle,
                start: begin,
                way,
                turn: Some((toward, radius)),
            });
            at = corner + next_way * cut;
        }
        flight
    }

    fn push(&mut self, part: Part) {
        self.parts.push(Part {
            from: self.length,
            ..part
        });
        self.length += part.length;
    }

    fn leg(&mut self, from: Vec3, to: Vec3) {
        let length = from.distance(to);
        if length > 1e-3 {
            self.push(Part {
                from: 0.0,
                length,
                start: from,
                way: (to - from) / length,
                turn: None,
            });
        }
    }

    pub fn length(&self) -> f32 {
        self.length
    }

    pub fn end_speed(&self) -> f32 {
        self.end_speed
    }

    pub fn seconds(&self) -> f32 {
        2.0 * self.length / (self.speed + self.end_speed).max(1e-3)
    }

    /// How far a ship is after `seconds`, and how fast.
    fn along(&self, seconds: f32) -> (f32, f32) {
        let gains = (self.end_speed - self.speed) / self.seconds().max(1e-3);
        let along = self.speed * seconds + 0.5 * gains * seconds * seconds;
        (along.clamp(0.0, self.length), self.speed + gains * seconds)
    }

    fn part(&self, along: f32) -> &Part {
        let next = self.parts.partition_point(|part| part.from <= along);
        &self.parts[next.max(1) - 1]
    }

    /// The place, the way and how sharply the path turns to the left.
    fn on(&self, along: f32) -> (Vec3, Vec3, f32) {
        let part = self.part(along);
        let gone = along - part.from;
        match part.turn {
            None => (part.start + part.way * gone, part.way, 0.0),
            Some((toward, radius)) => {
                let (sin, cos) = (gone / radius).sin_cos();
                let at = part.start + (part.way * sin + toward * (1.0 - cos)) * radius;
                let left = part.way.cross(toward).z;
                (at, part.way * cos + toward * sin, left / radius)
            }
        }
    }

    /// How far a ship is `seconds` after its start, in metres.
    pub fn metres_at(&self, seconds: f32) -> f32 {
        self.along(seconds).0
    }

    /// The place `metres` along the path.
    pub fn place_at(&self, metres: f32) -> Vec3 {
        self.on(metres.clamp(0.0, self.length)).0
    }

    /// Where a ship is `seconds` after its start. Its nose (+Y) points along
    /// the path, and it leans into a turn as far as the speed asks for.
    pub fn at(&self, seconds: f32) -> Flown {
        let (along, speed) = self.along(seconds);
        let (at, way, _) = self.on(along);
        let samples = [-1.0, -0.6, -0.2, 0.2, 0.6, 1.0];
        let left = (samples.iter())
            .map(|part| {
                self.on((along + part * ROLL_S * speed).clamp(0.0, self.length))
                    .2
            })
            .sum::<f32>()
            / samples.len() as f32;
        let lean = (speed * speed * left / GRAVITY).atan();
        let right = way.cross(Vec3::Z).normalize_or(Vec3::X);
        let level = Quat::from_mat3(&Mat3::from_cols(right, way, right.cross(way)));
        Flown {
            at,
            turn: level * Quat::from_rotation_y(-lean),
            along,
        }
    }
}
