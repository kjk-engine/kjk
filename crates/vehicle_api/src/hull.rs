//! Where a shot hits a vehicle: the boxes of its hull and of its parts.

use collision::box_tree::{Met, meets_box};
use sim_core::DetQuat;
use sim_core::math::{fmax, fmin};

use crate::catalog::{VehicleDef, turned};

/// A box that a shot can hit, in metres and along the axes of the vehicle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct HitBox {
    at: [f32; 3],
    half: [f32; 3],
    /// It turns a direction of the vehicle into one of the box. A box that is
    /// not turned has none.
    into: Option<DetQuat>,
}

/// What a shot hit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Struck {
    /// Where on the way of the shot, from 0 to 1.
    pub fraction: f32,
    /// The place in the list of hardpoints of the part that was hit.
    pub part: Option<usize>,
}

impl HitBox {
    pub fn new(at: [f32; 3], half: [f32; 3], turn_deg: [f32; 3]) -> Self {
        let into = (turn_deg != [0.0; 3]).then(|| turned(turn_deg).inverse());
        Self { at, half, into }
    }

    /// How far from the middle of the vehicle the box goes.
    pub fn reach(&self) -> f32 {
        let long = |v: [f32; 3]| v.iter().map(|part| part * part).sum::<f32>().sqrt();
        long(self.at) + long(self.half)
    }

    /// A place of the vehicle, seen from the middle of the box and along its axes.
    fn inside(&self, point: [f32; 3]) -> [f32; 3] {
        let point = std::array::from_fn(|axis| point[axis] - self.at[axis]);
        self.into.map_or(point, |into| into.turn_f32(point))
    }

    /// Where a sphere of `radius` touches the box first.
    fn met(&self, from: [f32; 3], to: [f32; 3], radius: f32) -> Option<Met> {
        let met = meets_box(self.half, self.inside(from), self.inside(to), radius)?;
        let normal = (self.into).map_or(met.normal, |into| into.inverse().turn_f32(met.normal));
        Some(Met { normal, ..met })
    }

    /// Whether the box is less than `radius` away from `at`.
    fn holds(&self, at: [f32; 3], radius: f32) -> bool {
        let at = self.inside(at);
        let out: [f32; 3] = std::array::from_fn(|axis| fmax(at[axis].abs() - self.half[axis], 0.0));
        out.iter().map(|part| part * part).sum::<f32>() < radius * radius
    }

    /// Where a shot of `radius` on its way from `from` to `to` enters the box,
    /// and where it leaves it again, as fractions of the way. The corners of the
    /// box are not rounded, so a thick shot hits them a little early.
    fn crossed(&self, from: [f32; 3], to: [f32; 3], radius: f32) -> Option<[f32; 2]> {
        let (from, to) = (self.inside(from), self.inside(to));
        let (mut first, mut last) = (0.0_f32, 1.0_f32);
        for axis in 0..3 {
            let half = self.half[axis] + radius;
            let way = to[axis] - from[axis];
            if way == 0.0 {
                if from[axis] < -half || from[axis] > half {
                    return None;
                }
                continue;
            }
            let (a, b) = ((-half - from[axis]) / way, (half - from[axis]) / way);
            first = fmax(first, fmin(a, b));
            last = fmin(last, fmax(a, b));
        }
        (first <= last).then_some([first, last])
    }
}

impl VehicleDef {
    /// Whether the vehicle has a baked shape. It can be open inside, as a hangar is.
    pub fn is_shaped(&self) -> bool {
        !self.shapes.is_empty()
    }

    /// Where a sphere of `radius` on its way from `from` to `to` touches the baked
    /// shape first, or the boxes of the hull when there is none. Both places are in
    /// metres from the middle of the vehicle, along its axes.
    pub fn met(&self, from: [f32; 3], to: [f32; 3], radius: f32) -> Option<Met> {
        let shapes = self
            .shapes
            .iter()
            .map(|shape| shape.sweep(from, to, radius));
        let boxes = (self.hull.iter())
            .filter(|_| !self.is_shaped())
            .map(|hull| hull.met(from, to, radius));
        (shapes.chain(boxes).flatten()).reduce(|a, b| if b.fraction < a.fraction { b } else { a })
    }

    /// Whether the baked shape, or the hull without one, is less than `radius` away
    /// from `at`.
    pub fn holds(&self, at: [f32; 3], radius: f32) -> bool {
        if self.is_shaped() {
            return self.shapes.iter().any(|shape| shape.touches(at, radius));
        }
        self.hull.iter().any(|hull| hull.holds(at, radius))
    }

    /// What a shot of `radius` hits on its way from `from` to `to`. Both are in
    /// metres from the middle of the vehicle, along its axes. A part is hit when
    /// the shot reaches its box before the hull stops it, or when the box is no
    /// more than `depth` metres behind that place.
    pub fn struck(&self, from: [f32; 3], to: [f32; 3], radius: f32, depth: f32) -> Option<Struck> {
        let hull = if self.is_shaped() {
            self.met(from, to, radius).map(|met| met.fraction)
        } else {
            (self.hull.iter())
                .filter_map(|hull| hull.crossed(from, to, radius))
                .map(|[first, _]| first)
                .reduce(fmin)
        };
        let way: [f32; 3] = std::array::from_fn(|axis| to[axis] - from[axis]);
        let long = way.iter().map(|part| part * part).sum::<f32>().sqrt();
        // Behind the hull the shot goes on for `depth` metres, which can be
        // further than its way in this tick.
        let deep = depth / fmax(long, f32::MIN_POSITIVE);
        let most = hull.map_or(1.0, |hull| hull + deep);
        let stretch = fmax(most, 1.0);
        let far: [f32; 3] = std::array::from_fn(|axis| from[axis] + way[axis] * stretch);
        let part = (self.targets.iter())
            .filter_map(|(nth, target)| {
                let [first, _] = target.crossed(from, far, radius)?;
                Some((first * stretch, *nth))
            })
            .filter(|(first, _)| *first <= most)
            .reduce(|a, b| if b.0 < a.0 { b } else { a });
        match (hull, part) {
            (None, None) => None,
            (Some(hull), None) => Some(Struck {
                fraction: hull,
                part: None,
            }),
            (hull, Some((first, nth))) => Some(Struck {
                fraction: hull.map_or(first, |hull| fmin(hull, first)),
                part: Some(nth),
            }),
        }
    }
}
