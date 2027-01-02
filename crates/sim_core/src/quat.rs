//! Rotations in fixed point, for the frames of cells and for crafts.
//!
//! A [`DetQuat`] is stored as whole numbers, so it has the same bits on every
//! machine. It can never be NaN or negative zero. The sums run in `f64` with
//! `+ - * /` and `sqrt` alone, which IEEE 754 rounds the same everywhere.

use crate::wire::{ByteReader, DecodeError, Writer};

/// A vector in `f64`. The frame layer works in it.
pub type DVec3 = [f64; 3];

/// One in the fixed point of a [`DetQuat`], with 30 bits after the point.
const ONE: i32 = 1 << 30;

/// How far the squared length of a stored quaternion can be from 1. Rounding
/// moves it by less than a hundredth of this.
const UNIT_SLACK: f64 = 1e-6;

/// The most that a body turns in one step, in radians. Faster spins turn this
/// much, so that the series in [`DetQuat::turned`] stays exact.
const MOST_TURN: f64 = 1.0;

/// A rotation, as a unit quaternion `[x, y, z, w]` in fixed point. It turns a
/// vector of the inner axes into one of the outer axes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DetQuat([i32; 4]);

impl Default for DetQuat {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl DetQuat {
    /// No rotation.
    pub const IDENTITY: Self = Self([0, 0, 0, ONE]);

    /// The rotation with these stored numbers. There is none when they are not
    /// a unit quaternion.
    pub fn from_raw(raw: [i32; 4]) -> Option<Self> {
        let squared: f64 = raw
            .map(|part| f64::from(part) / f64::from(ONE))
            .map(|part| part * part)
            .iter()
            .sum();
        ((squared - 1.0).abs() <= UNIT_SLACK).then_some(Self(raw))
    }

    /// The stored numbers `[x, y, z, w]`.
    pub const fn raw(self) -> [i32; 4] {
        self.0
    }

    /// The rotation nearest to `[x, y, z, w]`, which can have any length. Zero
    /// and numbers that are not finite give no rotation.
    pub fn nearest(q: [f64; 4]) -> Self {
        let length = q.iter().map(|part| part * part).sum::<f64>().sqrt();
        if !(length > 0.0 && length.is_finite()) {
            return Self::IDENTITY;
        }
        Self(q.map(|part| (part / length * f64::from(ONE)).round() as i32))
    }

    /// The unit quaternion `[x, y, z, w]` in `f64`.
    pub fn unit(self) -> [f64; 4] {
        let q = self.0.map(|part| f64::from(part) / f64::from(ONE));
        let length = q.iter().map(|part| part * part).sum::<f64>().sqrt();
        q.map(|part| part / length)
    }

    /// The rotation about `axis` by an angle whose half has this sine and
    /// cosine. The caller takes them from the sim's own trigonometry.
    pub fn about(axis: DVec3, half_sin: f64, half_cos: f64) -> Self {
        let length = dot(axis, axis).sqrt();
        if !(length > 0.0 && length.is_finite()) {
            return Self::IDENTITY;
        }
        let [x, y, z] = axis.map(|part| part / length * half_sin);
        Self::nearest([x, y, z, half_cos])
    }

    /// The way back.
    #[must_use]
    pub const fn inverse(self) -> Self {
        let [x, y, z, w] = self.0;
        Self([-x, -y, -z, w])
    }

    /// `self` after `inner`: what `inner` turned, this turns on. The answer is
    /// exact when one of the two is no rotation.
    #[must_use]
    pub fn after(self, inner: Self) -> Self {
        if inner == Self::IDENTITY {
            return self;
        }
        if self == Self::IDENTITY {
            return inner;
        }
        Self::nearest(product(self.unit(), inner.unit()))
    }

    /// `v` turned from the inner axes to the outer axes. No rotation leaves its
    /// bits as they are.
    pub fn turn(self, v: DVec3) -> DVec3 {
        if self == Self::IDENTITY {
            return v;
        }
        let [x, y, z, w] = self.unit();
        let u = [x, y, z];
        let twice = cross(u, v).map(|part| 2.0 * part);
        let across = cross(u, twice);
        std::array::from_fn(|axis| v[axis] + w * twice[axis] + across[axis])
    }

    /// [`Self::turn`] for a direction or a velocity in `f32`.
    pub fn turn_f32(self, v: [f32; 3]) -> [f32; 3] {
        if self == Self::IDENTITY {
            return v;
        }
        self.turn(v.map(f64::from)).map(|part| part as f32)
    }

    /// This rotation after a body has spun for `seconds`. `spin` is in radians
    /// per second about the body's own axes.
    ///
    /// The sine and the cosine of the half angle come from their series. The
    /// turn of one step is at most 1 radian, where the terms that are left out
    /// are smaller than the last bit of an `f64`.
    #[must_use]
    pub fn turned(self, spin: DVec3, seconds: f64) -> Self {
        let rate = dot(spin, spin).sqrt();
        if !(rate > 0.0 && rate.is_finite()) {
            return self;
        }
        let angle = crate::math::fmin_f64(rate * seconds, MOST_TURN);
        let half = 0.5 * angle;
        let square = half * half;
        let sin = half * series(square, [2.0, 4.0, 6.0, 8.0, 10.0, 12.0]);
        let cos = series(square, [1.0, 3.0, 5.0, 7.0, 9.0, 11.0]);
        let [x, y, z] = spin.map(|part| part / rate * sin);
        Self::nearest(product(self.unit(), [x, y, z, cos]))
    }

    /// This rotation after `share` of the shorter way to `to`. A share of 0 is
    /// this rotation and one of 1 is `to`. For angles of less than 90 degrees
    /// the turn is almost even.
    #[must_use]
    pub fn towards(self, to: Self, share: f64) -> Self {
        if share >= 1.0 {
            return to;
        }
        let (from, to) = (self.unit(), to.unit());
        let share = if quat_dot(from, to) < 0.0 {
            [1.0 - share, -share]
        } else {
            [1.0 - share, share]
        };
        Self::nearest(std::array::from_fn(|part| {
            from[part] * share[0] + to[part] * share[1]
        }))
    }

    /// Twice the sine of half the angle between the two rotations. That is the
    /// angle in radians for small angles, and 2 for half a turn.
    pub fn apart(self, other: Self) -> f64 {
        let along = quat_dot(self.unit(), other.unit());
        2.0 * crate::math::fmax_f64(1.0 - along * along, 0.0).sqrt()
    }

    pub fn encode(self, out: &mut Writer) {
        for part in self.0 {
            out.u32(part as u32);
        }
    }

    pub fn decode(input: &mut ByteReader<'_>) -> Result<Self, DecodeError> {
        let at = input.at();
        let raw = [input.u32()?, input.u32()?, input.u32()?, input.u32()?];
        Self::from_raw(raw.map(|part| part as i32)).ok_or_else(|| input.invalid("rotation", at))
    }
}

/// A series in the square of an angle. With `[1, 3, ...]` it is the angle's
/// cosine. With `[2, 4, ...]` it is the angle's sine divided by the angle.
fn series(square: f64, firsts: [f64; 6]) -> f64 {
    firsts.iter().rev().fold(1.0, |sum, first| {
        1.0 - square / (first * (first + 1.0)) * sum
    })
}

fn product(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    let [ax, ay, az, aw] = a;
    let [bx, by, bz, bw] = b;
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

fn quat_dot(a: [f64; 4], b: [f64; 4]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3]
}

pub fn dot(a: DVec3, b: DVec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn cross(a: DVec3, b: DVec3) -> DVec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
