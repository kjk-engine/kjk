//! What a craft can run into: the level with its doors, and other crafts.

use collision::{Body, Capsule, CollisionWorld, Contents, Extents, Shape, Trace};
use sim_core::SimId;
use sim_core::math::{Vec3, add, dot, fclamp, scale, sub};
use sim_world::BODY;
use sim_world::craft::RigidState;
use vehicle_api::{Surroundings, Touch, VehicleDef};

/// What stops a craft: everything that stops a character, but for the bodies of
/// characters. The walls along the open edge of a walkmesh are among it, because
/// there is no ground behind them.
const STOPS_A_CRAFT: Contents = Contents(Contents::PLAYER_SOLID.0 & !Contents::BODY.0);

/// The hull of a craft as spheres, in metres of its cell.
pub(super) struct Hull {
    pub id: SimId,
    spheres: Vec<(Vec3, f32)>,
}

impl Hull {
    pub fn of(id: SimId, vehicle: &VehicleDef, body: &RigidState) -> Self {
        let middle = body.pos.metres_f32();
        let spheres = (vehicle.bumpers.iter())
            .map(|bumper| {
                let at = add(middle, body.rot.turn_f32(bumper.at));
                (at, bumper.radius)
            })
            .collect();
        Self { id, spheres }
    }

    /// The boxes that a character on foot runs into.
    pub fn bodies(&self) -> impl Iterator<Item = Body> {
        self.spheres.iter().map(|(at, radius)| Body {
            entity: self.id.0 | BODY,
            min: at.map(|part| part - radius),
            max: at.map(|part| part + radius),
            contents: Contents::SOLID,
        })
    }

    /// Whether the hull reaches into the box from `min` to `max`.
    pub fn is_in(&self, min: Vec3, max: Vec3) -> bool {
        self.spheres.iter().any(|(at, radius)| {
            let outside: Vec3 =
                std::array::from_fn(|axis| at[axis] - fclamp(at[axis], min[axis], max[axis]));
            dot(outside, outside) < radius * radius
        })
    }

    /// Whether a part of both hulls is at the same place.
    pub fn touches(&self, other: &Self) -> bool {
        self.spheres.iter().any(|(at, radius)| {
            (other.spheres.iter()).any(|(theirs, wide)| {
                let (apart, reach) = (sub(*at, *theirs), radius + wide);
                dot(apart, apart) < reach * reach
            })
        })
    }

    /// Where a sphere of `radius` on its way from `from` to `to` meets the hull.
    /// A sphere that is inside already is only kept from going in further.
    fn sweep(&self, from: Vec3, to: Vec3, radius: f32) -> Option<Touch> {
        let way = sub(to, from);
        let long = dot(way, way);
        let mut first: Option<Touch> = None;
        for (at, own) in &self.spheres {
            let apart = sub(from, *at);
            let reach = own + radius;
            let (closing, gap) = (dot(apart, way), dot(apart, apart) - reach * reach);
            if closing >= 0.0 || long <= 0.0 {
                continue;
            }
            let fraction = if gap <= 0.0 {
                0.0
            } else {
                let root = closing * closing - long * gap;
                if root < 0.0 {
                    continue;
                }
                (-closing - root.sqrt()) / long
            };
            if fraction > 1.0 || first.is_some_and(|first| first.fraction <= fraction) {
                continue;
            }
            let out = add(apart, scale(way, fraction));
            let length = dot(out, out).sqrt();
            if length > 0.0 {
                first = Some(Touch {
                    fraction,
                    normal: scale(out, 1.0 / length),
                    inside: false,
                    entity: Some(self.id.0),
                });
            }
        }
        first
    }
}

/// Whether nothing of the level is inside of `hull`, and no wall is between
/// `from` and `middle` or between `middle` and any part of the hull.
pub(super) fn is_free(world: &dyn CollisionWorld, hull: &Hull, from: Vec3, middle: Vec3) -> bool {
    let open = |from: Vec3, to: Vec3| {
        let way = world.trace(from, to, &Extents::POINT, STOPS_A_CRAFT);
        way.fraction >= 1.0 && !way.start_solid
    };
    open(from, middle)
        && hull.spheres.iter().all(|(at, radius)| {
            let ball = ball(*radius);
            open(middle, *at) && !world.sweep(*at, *at, &ball, STOPS_A_CRAFT).start_solid
        })
}

fn ball(radius: f32) -> Shape {
    Shape::Capsule(Capsule {
        center: [0.0; 3],
        radius,
        half_height: radius,
    })
}

/// What is around the craft `own`.
pub(super) struct Around<'a> {
    pub world: &'a dyn CollisionWorld,
    pub hulls: &'a [Hull],
    pub own: SimId,
}

impl Around<'_> {
    /// The first of what the level and what the other crafts stop.
    fn first(&self, level: Trace, from: Vec3, to: Vec3, radius: f32) -> Option<Touch> {
        let level = (level.fraction < 1.0 || level.all_solid).then_some(Touch {
            fraction: level.fraction,
            normal: level.plane.normal,
            inside: level.all_solid,
            entity: level.entity,
        });
        (self.hulls.iter())
            .filter(|hull| hull.id != self.own)
            .filter_map(|hull| hull.sweep(from, to, radius))
            .chain(level)
            .reduce(|a, b| if b.fraction < a.fraction { b } else { a })
    }
}

impl Surroundings for Around<'_> {
    fn ray(&self, from: Vec3, to: Vec3) -> Option<Touch> {
        let level = (self.world).trace(from, to, &Extents::POINT, STOPS_A_CRAFT);
        self.first(level, from, to, 0.0)
    }

    fn sweep(&self, from: Vec3, to: Vec3, radius: f32) -> Option<Touch> {
        let level = (self.world).sweep(from, to, &ball(radius), STOPS_A_CRAFT);
        self.first(level, from, to, radius)
    }
}
