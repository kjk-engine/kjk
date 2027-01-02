//! The paths that vehicles follow.

use record_types::{FieldError, FromRecord, Value};
use sim_core::math::{Vec3, add, dot, scale, sub};
use sim_core::{CraftPos, InternId, RigidXform};

use crate::records::PathRecord;

/// How far apart two places of the finished curve are at most, in metres.
const STEP_M: f32 = 1.0;

/// Into how many steps the curve between two places of the record is cut at most.
const MOST_STEPS: usize = 256;

/// How many places the curve of a path has at most.
const MOST_PLACES: usize = 65_536;

/// How many places the curves of all paths have together at most.
pub(crate) const MOST_PLACES_IN_ALL: usize = 1_048_576;

/// A checked path. It is a row of places that are close together, and each of them
/// knows how far along the path it is.
#[derive(Debug, Clone, PartialEq)]
pub struct PathDef {
    pub id: InternId,
    /// The id of the record as a text.
    pub name: String,
    pub closed: bool,
    /// A closed path has its first place at the end again.
    places: Vec<Vec3>,
    /// How far each place is from the first one along the path, in metres.
    along: Vec<f64>,
}

/// A place on a path.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OnPath {
    pub at: Vec3,
    /// The way that the path goes on, with a length of 1.
    pub ahead: Vec3,
}

impl PathDef {
    pub(crate) fn read(id: InternId, name: &str, value: &Value) -> Result<Self, FieldError> {
        let record = PathRecord::read(value, "")?;
        let wrong = |says: String| FieldError::new("points", says);
        let count = record.points.len();
        let least = if record.closed { 3 } else { 2 };
        if count < least {
            return Err(wrong(format!(
                "the path has {count} places, and it needs at least {least}"
            )));
        }
        // The distance between places that are too far away would be no number any more.
        let is_out = |at: &Vec3| CraftPos::from_metres(at.map(f64::from)).is_none();
        if let Some(nth) = record.points.iter().position(is_out) {
            return Err(wrong(format!(
                "the place {} is too far away. No vehicle can get there",
                nth + 1
            )));
        }
        let (mut places, mut along) = (vec![record.points[0]], vec![0.0_f64]);
        let far = |a: Vec3, b: Vec3| {
            let way = sub(b, a);
            dot(way, way).sqrt()
        };
        let point = |nth: isize| -> Vec3 {
            let last = count as isize - 1;
            let nth = if record.closed {
                nth.rem_euclid(count as isize)
            } else {
                nth.clamp(0, last)
            };
            record.points[nth as usize]
        };
        let pieces = if record.closed { count } else { count - 1 };
        for piece in 0..pieces as isize {
            let [before, from, to, after] = [-1, 0, 1, 2].map(|by| point(piece + by));
            let long = far(from, to);
            if long < 0.01 {
                return Err(wrong(format!(
                    "the places {} and {} are the same",
                    piece + 1,
                    (piece + 1) % count as isize + 1
                )));
            }
            let steps = ((long / STEP_M) as usize + 1).min(MOST_STEPS);
            for step in 1..=steps {
                let share = step as f32 / steps as f32;
                let place = if step == steps {
                    to
                } else {
                    curve([before, from, to, after], share)
                };
                let last = places.last().copied().unwrap_or(from);
                let so_far = along.last().copied().unwrap_or(0.0);
                places.push(place);
                along.push(so_far + f64::from(far(last, place)));
            }
            if places.len() > MOST_PLACES {
                return Err(wrong(format!(
                    "the path is too long. Its curve can have {MOST_PLACES} places"
                )));
            }
        }
        Ok(Self {
            id,
            name: name.to_string(),
            closed: record.closed,
            places,
            along,
        })
    }

    /// How many places the finished curve has.
    pub(crate) fn places(&self) -> usize {
        self.places.len()
    }

    /// How long the path is, in metres.
    pub fn long(&self) -> f64 {
        self.along.last().copied().unwrap_or(0.0)
    }

    /// `far` metres along the path as a number from 0 to its length. A closed path
    /// starts again after its end. An open path ends there.
    pub fn within(&self, far: f64) -> f64 {
        let long = self.long();
        if self.closed && long > 0.0 {
            let rounds = (far / long).floor();
            far - rounds * long
        } else if far < 0.0 {
            0.0
        } else if far > long {
            long
        } else {
            far
        }
    }

    /// The place `far` metres along the path.
    pub fn at(&self, far: f64) -> OnPath {
        let far = self.within(far);
        let last = self.places.len() - 2;
        let nth = (self.along.partition_point(|along| *along <= far)).clamp(1, last + 1) - 1;
        let long = self.along[nth + 1] - self.along[nth];
        let share = if long > 0.0 {
            ((far - self.along[nth]) / long) as f32
        } else {
            0.0
        };
        let (from, to) = (self.places[nth], self.places[nth + 1]);
        let at = add(from, scale(sub(to, from), share));
        // The direction turns evenly from one place to the next, so a vehicle
        // does not jerk at each of them.
        let way = add(
            scale(self.heading(nth), 1.0 - share),
            scale(self.heading(nth + 1), share),
        );
        let length = dot(way, way).sqrt();
        OnPath {
            at,
            ahead: if length > 1e-6 {
                scale(way, 1.0 / length)
            } else {
                self.heading(nth)
            },
        }
    }

    /// The place `far` metres along the path in another cell, in which the path lies as `rails`
    /// says.
    pub fn seen_from(&self, rails: RigidXform, far: f64) -> OnPath {
        let on = self.at(far);
        if rails == RigidXform::IDENTITY {
            return on;
        }
        OnPath {
            at: rails.apply_metres(on.at),
            ahead: rails.turn(on.ahead),
        }
    }

    /// The direction of the path at the place `nth`.
    fn heading(&self, nth: usize) -> Vec3 {
        let last = self.places.len() - 1;
        let before = match nth {
            0 if self.closed => last - 1,
            0 => 0,
            nth => nth - 1,
        };
        let after = match nth {
            nth if nth < last => nth + 1,
            _ if self.closed => 1,
            _ => last,
        };
        let way = sub(self.places[after], self.places[before]);
        let length = dot(way, way).sqrt();
        if length > 1e-6 {
            scale(way, 1.0 / length)
        } else {
            [1.0, 0.0, 0.0]
        }
    }

    /// How far along the path the place is that is closest to `at`.
    pub fn nearest(&self, at: Vec3) -> f64 {
        let mut best = (f32::MAX, 0.0_f64);
        for nth in 0..self.places.len() - 1 {
            let (from, way) = (
                self.places[nth],
                sub(self.places[nth + 1], self.places[nth]),
            );
            let long = dot(way, way);
            let share = if long > 0.0 {
                sim_core::math::fclamp(dot(sub(at, from), way) / long, 0.0, 1.0)
            } else {
                0.0
            };
            let off = sub(at, add(from, scale(way, share)));
            let far = dot(off, off);
            if far < best.0 {
                let piece = self.along[nth + 1] - self.along[nth];
                best = (far, self.along[nth] + piece * f64::from(share));
            }
        }
        best.1
    }
}

/// The place at `t`, from 0 to 1, on the smooth curve from the second place to
/// the third one (a Catmull-Rom spline).
fn curve([a, b, c, d]: [Vec3; 4], t: f32) -> Vec3 {
    std::array::from_fn(|axis| {
        let (a, b, c, d) = (a[axis], b[axis], c[axis], d[axis]);
        let cubic = -a + 3.0 * b - 3.0 * c + d;
        let square = 2.0 * a - 5.0 * b + 4.0 * c - d;
        0.5 * (2.0 * b + t * (c - a + t * (square + t * cubic)))
    })
}
