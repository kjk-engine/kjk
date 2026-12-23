//! What a craft can run into: the level with its doors, and other crafts.

use collision::{Body, Capsule, CollisionWorld, Contents, Extents, Shape, Trace};
use sim_core::SimId;
use sim_core::math::{Vec3, add, dot, fclamp, fmin, scale, sub};
use sim_world::BODY;
use sim_world::craft::RigidState;
use vehicle_api::{Surroundings, Touch, VehicleDef};

/// What stops a craft on the ground: everything that stops a character, but for the
/// bodies of characters. The walls along the open edge of a walkmesh are among it,
/// because there is no ground behind them.
const STOPS_A_CRAFT: Contents = Contents(Contents::PLAYER_SOLID.0 & !Contents::BODY.0);

/// What stops a craft that flies. It needs no ground, so the walls along the edge of
/// a walkmesh, which are up to 100 m high, do not count.
const STOPS_A_FLIGHT: Contents = Contents(STOPS_A_CRAFT.0 & !Contents::WALK_CLIP.0);

/// How thick a ray is that looks for the ground, in metres. The triangles of a
/// walkmesh have gaps of a few millimetres between them, and a ray without any
/// thickness falls through these.
const RAY_M: f32 = 0.04;

/// The hull of a craft, in metres of its cell. Its spheres are what a character on
/// foot runs into. Other crafts meet the boxes of its hull, or its baked shape.
pub(super) struct Hull<'a> {
    pub id: SimId,
    spheres: Vec<(Vec3, f32)>,
    vehicle: &'a VehicleDef,
    body: RigidState,
}

impl<'a> Hull<'a> {
    pub fn of(id: SimId, vehicle: &'a VehicleDef, body: &RigidState) -> Self {
        let middle = body.pos.metres_f32();
        let spheres = (vehicle.bumpers.iter())
            .map(|bumper| {
                let at = add(middle, body.rot.turn_f32(bumper.at));
                (at, bumper.radius)
            })
            .collect();
        Self {
            id,
            spheres,
            vehicle,
            body: *body,
        }
    }

    /// A place of the cell, seen from the craft.
    fn inside(&self, at: Vec3) -> Vec3 {
        let into = self.body.rot.inverse();
        into.turn_f32(sub(at, self.body.pos.metres_f32()))
    }

    /// Whether one of the spheres of `other` reaches into this hull.
    fn holds(&self, other: &Self) -> bool {
        (other.spheres.iter()).any(|(at, radius)| self.vehicle.holds(self.inside(*at), *radius))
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
        let half = scale(sub(max, min), 0.5);
        if self.vehicle.is_shaped() {
            // The sphere around the box, so that nobody is put into a wall.
            let middle = self.inside(add(min, half));
            return self.vehicle.holds(middle, dot(half, half).sqrt());
        }
        self.spheres.iter().any(|(at, radius)| {
            let outside: Vec3 =
                std::array::from_fn(|axis| at[axis] - fclamp(at[axis], min[axis], max[axis]));
            dot(outside, outside) < radius * radius
        })
    }

    /// Whether a part of both hulls is at the same place. A ship in the hangar of a
    /// station does not touch it, although the hangar is among the station's
    /// spheres.
    pub fn touches(&self, other: &Self) -> bool {
        match (self.vehicle.is_shaped(), other.vehicle.is_shaped()) {
            (true, _) => self.holds(other),
            (false, true) => other.holds(self),
            (false, false) => self.holds(other) || other.holds(self),
        }
    }

    /// Where a sphere of `radius` on its way from `from` to `to` meets the hull.
    /// A sphere that is inside already is only kept from going in further.
    fn sweep(&self, from: Vec3, to: Vec3, radius: f32) -> Option<Touch> {
        let met = (self.vehicle).met(self.inside(from), self.inside(to), radius)?;
        Some(Touch {
            fraction: met.fraction,
            normal: self.body.rot.turn_f32(met.normal),
            inside: false,
            entity: Some(self.id.0),
        })
    }
}

/// Whether nothing of the level is inside of `hull`, and no wall is between
/// `from` and `middle` or between `middle` and any part of the hull.
pub(super) fn is_free(
    world: &dyn CollisionWorld,
    hull: &Hull<'_>,
    from: Vec3,
    middle: Vec3,
) -> bool {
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
    pub hulls: &'a [Hull<'a>],
    pub own: SimId,
    /// Whether the craft flies.
    pub flies: bool,
}

impl Around<'_> {
    fn stops(&self) -> Contents {
        match self.flies {
            true => STOPS_A_FLIGHT,
            false => STOPS_A_CRAFT,
        }
    }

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
        let mut level = (self.world).sweep(from, to, &ball(RAY_M), self.stops());
        if level.fraction < 1.0 && !level.all_solid {
            // The ball stops before its middle is at the surface. The ray goes on
            // until it is there.
            let way = sub(to, from);
            let into = -dot(way, level.plane.normal);
            let rest = if into > 0.0 { RAY_M / into } else { 1.0 };
            level.fraction = fmin(level.fraction + rest, 1.0);
        }
        self.first(level, from, to, 0.0)
    }

    fn sweep(&self, from: Vec3, to: Vec3, radius: f32) -> Option<Touch> {
        let level = (self.world).sweep(from, to, &ball(radius), self.stops());
        self.first(level, from, to, radius)
    }
}
