//! Which of a character's capsules may shade a cell of the ground.
//!
//! A character is about fifteen capsules, and a point of the ground lies in
//! the shadow of two or three of them. The plan of the ground (`shade_plan`)
//! tells the shader which, so it does not try the others at every pixel.

use bevy::prelude::*;

use crate::shadows::GpuCapsule;

/// How many bits a pair of the plan has for the capsules. The last one stands
/// for its own capsule and for all after it.
pub const LIMBS: u32 = 16;

/// How many capsules are worked out side by side.
const LANES: usize = 8;

/// A character's capsules, each number of them in a row of its own.
pub struct Limbs(Vec<Lanes>);

#[derive(Clone, Copy)]
struct Lanes {
    /// One end, and the way from it to the other.
    end: [[f32; LANES]; 3],
    span: [[f32; LANES]; 3],
    length2: [f32; LANES],
    radius: [f32; LANES],
}

/// The light that a point of the ground sees.
#[derive(Clone, Copy, Debug)]
pub struct Beam {
    pub toward: Vec3,
    pub distance: f32,
    /// The sine of half the angle that it spans.
    pub source: f32,
    /// How far its place moves for each metre that the point moves.
    pub follows: f32,
}

/// The light that the points over a place of the ground see, from above.
#[derive(Clone, Copy, Debug)]
pub struct Above {
    pub toward: Vec2,
    /// How far off it is on the ground.
    pub distance: f32,
    /// How high it hangs.
    pub height: f32,
    /// As `Beam::source`, for each metre on the ground.
    pub source: f32,
    /// How many metres the steepest way to it has for each metre on the ground.
    pub steep: f32,
    /// Nothing under this height matters.
    pub low: f32,
}

impl Limbs {
    pub fn new(capsules: &[GpuCapsule]) -> Limbs {
        let lanes = capsules.chunks(LANES).map(|chunk| {
            // A lane without a capsule compares as false whatever is asked.
            let mut lanes = Lanes {
                end: [[f32::NAN; LANES]; 3],
                span: [[f32::NAN; LANES]; 3],
                length2: [f32::NAN; LANES],
                radius: [f32::NAN; LANES],
            };
            for (lane, capsule) in chunk.iter().enumerate() {
                let (end, span) = (capsule.a.truncate(), (capsule.b - capsule.a).truncate());
                for axis in 0..3 {
                    lanes.end[axis][lane] = end[axis];
                    lanes.span[axis][lane] = span[axis];
                }
                lanes.length2[lane] = span.length_squared();
                lanes.radius[lane] = capsule.a.w;
            }
            lanes
        });
        Limbs(lanes.collect())
    }

    /// The capsules that may hide a part of `beam` from a point within `slack`
    /// metres of `at`, a bit for each (`LIMBS`).
    pub fn hiding(&self, at: Vec3, slack: f32, beam: &Beam) -> u32 {
        // How much farther the light is off its way at a metre from the point.
        let turn = slack * (1.0 + beam.follows) / beam.distance.max(1e-3);
        self.marked(|lanes| lanes.hiding(at, slack, turn, beam))
    }

    /// The capsules that may hide a part of `light` from anything over the
    /// ground within `slack` metres of `at`, and no higher than how high.
    pub fn hiding_over(&self, at: Vec2, slack: f32, light: &Above) -> (u32, f32) {
        self.highest(|lanes| lanes.hiding_over(at, slack, light))
    }

    /// The capsules within `reach` metres of anything over the ground within
    /// `slack` metres of `at`, and no higher than how high.
    pub fn touching_over(&self, at: Vec2, slack: f32, reach: f32) -> (u32, f32) {
        self.highest(|lanes| lanes.touching_over(at, slack, reach))
    }

    /// The capsules with a height, and the highest of these.
    fn highest(&self, of: impl Fn(&Lanes) -> [f32; LANES]) -> (u32, f32) {
        let mut highest = f32::MIN;
        let marked = self.marked(|lanes| {
            let heights = of(lanes);
            highest = heights.iter().copied().fold(highest, f32::max);
            heights.map(|height| height > f32::MIN)
        });
        (marked, highest)
    }

    /// The capsules within `reach` metres of a point within `slack` metres of
    /// `at`.
    pub fn touching(&self, at: Vec3, slack: f32, reach: f32) -> u32 {
        self.marked(|lanes| lanes.touching(at, slack + reach))
    }

    fn marked(&self, mut of: impl FnMut(&Lanes) -> [bool; LANES]) -> u32 {
        let mut bits = 0u32;
        for (row, lanes) in self.0.iter().enumerate() {
            for (lane, hides) in of(lanes).into_iter().enumerate() {
                let bit = ((row * LANES + lane) as u32).min(LIMBS - 1);
                bits |= u32::from(hides) << bit;
            }
        }
        bits
    }
}

impl Lanes {
    /// `odyssey_shadows.wesl`'s `capsule_occlusion`, for whether it is more
    /// than nothing.
    ///
    /// The shader compares two angles seen from the point: from the light to
    /// the capsule, and half the capsule's width and half the light's. The
    /// capsule hides nothing where the line to the light passes it by more
    /// than its radius and the light's width there. No line from a point within
    /// `slack` lies farther than that from the line from `at`.
    #[inline]
    fn hiding(&self, at: Vec3, slack: f32, turn: f32, beam: &Beam) -> [bool; LANES] {
        let (toward, distance) = (beam.toward, beam.distance);
        let ([ex, ey, ez], [sx, sy, sz]) = (&self.end, &self.span);
        let mut hides = [false; LANES];
        // Plain numbers, not vectors, so that the lanes are worked out at once.
        for i in 0..LANES {
            let (x, y, z) = (ex[i] - at.x, ey[i] - at.y, ez[i] - at.z);
            let ahead = x * toward.x + y * toward.y + z * toward.z;
            let along = sx[i] * toward.x + sy[i] * toward.y + sz[i] * toward.z;
            let across = (self.length2[i] - along * along).max(1e-6);
            let on_span = x * sx[i] + y * sy[i] + z * sz[i];
            let part = ((along * ahead - on_span) / across).clamp(0.0, 1.0);
            let (nx, ny, nz) = (x + sx[i] * part, y + sy[i] * part, z + sz[i] * part);
            let nearest_ahead = ahead + along * part;
            let beside2 = nx * nx + ny * ny + nz * nz - nearest_ahead * nearest_ahead;
            let end2 = x * x + y * y + z * z;
            let far = end2.max(end2 + 2.0 * on_span + self.length2[i]).sqrt();
            let wide = self.radius[i] + slack + (far + slack) * beam.source;
            let loose = slack + far * turn;
            let (first, last) = (ahead.min(ahead + along), ahead.max(ahead + along));
            hides[i] = (beside2 < wide * wide) & (last > -loose) & (first < distance + loose);
        }
        hides
    }

    /// `hiding`, seen from above: how high each capsule's shadow reaches there,
    /// or `f32::MIN` where it shades nothing over `Above::low`.
    ///
    /// From above the way to a capsule and the way to the light look no farther
    /// apart than they are. A shadow's edge is the line from the light over the
    /// capsule's top. It rises from the ground there where the capsule is higher
    /// than the light, and sinks where it is lower.
    #[inline]
    fn hiding_over(&self, at: Vec2, slack: f32, light: &Above) -> [f32; LANES] {
        let (toward, distance) = (light.toward, light.distance);
        let ([ex, ey, ez], [sx, sy, sz]) = (&self.end, &self.span);
        let (least, most) = ((distance - 2.0 * slack).max(1e-3), distance + 2.0 * slack);
        let turn = 2.0 * slack / least;
        let mut heights = [f32::MIN; LANES];
        for i in 0..LANES {
            let (x, z) = (ex[i] - at.x, ez[i] - at.y);
            let ahead = x * toward.x + z * toward.y;
            let along = sx[i] * toward.x + sz[i] * toward.y;
            let length2 = sx[i] * sx[i] + sz[i] * sz[i];
            let across = (length2 - along * along).max(1e-6);
            let on_span = x * sx[i] + z * sz[i];
            let part = ((along * ahead - on_span) / across).clamp(0.0, 1.0);
            let (nx, nz) = (x + sx[i] * part, z + sz[i] * part);
            let nearest_ahead = ahead + along * part;
            let beside2 = nx * nx + nz * nz - nearest_ahead * nearest_ahead;
            let end2 = x * x + z * z;
            let far = end2.max(end2 + 2.0 * on_span + length2).sqrt();
            // The way to the capsule itself may be a little steeper than the
            // way to the light.
            let wide = 1.3 * (self.radius[i] + slack + (far + slack) * light.source);
            let loose = slack + far * turn + wide;
            let (first, last) = (ahead.min(ahead + along), ahead.max(ahead + along));
            // How far toward the light the capsule is.
            let near = (first - loose).max(0.0) / most;
            let far = (last + loose) / least;
            let top = ey[i].max(ey[i] + sy[i]) + wide * light.steep;
            let over = top - light.height;
            let sinks = top + over * near / (1.0 - near).max(1e-3);
            let rises = if far < 1.0 {
                top + over * far / (1.0 - far)
            } else {
                f32::MAX
            };
            let height = if over < 0.0 { sinks } else { rises };
            let hides = (beside2 < wide * wide)
                & (last > -loose)
                & (first < distance + loose)
                & (height > light.low);
            heights[i] = if hides { height } else { f32::MIN };
        }
        heights
    }

    #[inline]
    fn touching_over(&self, at: Vec2, slack: f32, reach: f32) -> [f32; LANES] {
        let ([ex, ey, ez], [sx, sy, sz]) = (&self.end, &self.span);
        let mut heights = [f32::MIN; LANES];
        for i in 0..LANES {
            let (x, z) = (ex[i] - at.x, ez[i] - at.y);
            let length2 = (sx[i] * sx[i] + sz[i] * sz[i]).max(1e-8);
            let part = (-(x * sx[i] + z * sz[i]) / length2).clamp(0.0, 1.0);
            let (x, z) = (x + sx[i] * part, z + sz[i] * part);
            let wide = self.radius[i] + reach;
            let touches = x * x + z * z < (wide + slack) * (wide + slack);
            let height = ey[i].max(ey[i] + sy[i]) + wide;
            heights[i] = if touches { height } else { f32::MIN };
        }
        heights
    }

    #[inline]
    fn touching(&self, at: Vec3, reach: f32) -> [bool; LANES] {
        let ([ex, ey, ez], [sx, sy, sz]) = (&self.end, &self.span);
        let mut touches = [false; LANES];
        for i in 0..LANES {
            let (x, y, z) = (ex[i] - at.x, ey[i] - at.y, ez[i] - at.z);
            let on_span = x * sx[i] + y * sy[i] + z * sz[i];
            let part = (-on_span / self.length2[i].max(1e-8)).clamp(0.0, 1.0);
            let (x, y, z) = (x + sx[i] * part, y + sy[i] * part, z + sz[i] * part);
            let wide = self.radius[i] + reach;
            touches[i] = x * x + y * y + z * z < wide * wide;
        }
        touches
    }
}
