//! What a craft can run into: the level with its doors, and other crafts.

use collision::{Body, Capsule, CollisionWorld, Contents, Extents, Shape, Trace};
use sim_core::SimId;
use sim_core::math::{Vec3, add, dot, fclamp, fmin, scale, sub};
use sim_world::BODY;
use sim_world::craft::RigidState;
use vehicle_api::{Surroundings, Touch, VehicleDef};

use super::craft_hulls::Hulls;
use super::craft_stages::MAX_DEPTH;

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

/// How far around the way of a craft in one tick other crafts are looked for, in
/// metres. Rays that look for the ground go this far. What goes further looks for the
/// crafts on its way by itself, so the number changes no result.
const NEAR_M: f32 = 15.0;

/// Room for the rounding of a distance, in metres.
const ROUNDING_M: f32 = 1.0;

/// How far the middle of a hull with this `reach` can be from a place when a part of the
/// hull is within `far` metres of it.
pub(super) fn room(far: f32, reach: f32) -> f32 {
    far + reach + ROUNDING_M
}

/// The hull of a craft, in metres of its cell. Its spheres are what a character on
/// foot runs into. Other crafts meet the boxes of its hull, or its baked shape.
pub(super) struct Hull<'a> {
    pub id: SimId,
    vehicle: &'a VehicleDef,
    body: RigidState,
    /// The place of `body` in metres of the cell.
    middle: Vec3,
}

impl<'a> Hull<'a> {
    pub fn of(id: SimId, vehicle: &'a VehicleDef, body: &RigidState) -> Self {
        Self {
            id,
            vehicle,
            body: *body,
            middle: body.pos.metres_f32(),
        }
    }

    pub fn middle(&self) -> Vec3 {
        self.middle
    }

    /// No part of the hull is further from its middle, in metres.
    pub fn reach(&self) -> f32 {
        self.vehicle.reach
    }

    /// The spheres that fill the hull. None of them goes further from the middle
    /// than the `reach` of the vehicle.
    fn spheres(&self) -> impl Iterator<Item = (Vec3, f32)> {
        self.vehicle.bumpers.iter().map(|bumper| {
            let at = add(self.middle, self.body.rot.turn_f32(bumper.at));
            (at, bumper.radius)
        })
    }

    /// Whether any part of the hull can be within `far` metres of `at`.
    pub fn is_near(&self, at: Vec3, far: f32) -> bool {
        let way = sub(at, self.middle);
        let far = room(far, self.reach());
        dot(way, way) <= far * far
    }

    /// A place of the cell, seen from the craft.
    fn inside(&self, at: Vec3) -> Vec3 {
        let into = self.body.rot.inverse();
        into.turn_f32(sub(at, self.middle))
    }

    /// How fast the hull moves at the place `at` of the cell, in metres per second.
    fn moves(&self, at: Vec3) -> Vec3 {
        self.body.velocity_at(self.inside(at))
    }

    /// Whether one of the spheres of `other` reaches into this hull.
    fn holds(&self, other: &Self) -> bool {
        (other.spheres()).any(|(at, radius)| self.vehicle.holds(self.inside(at), radius))
    }

    /// The boxes that a character on foot runs into.
    pub fn bodies(&self) -> impl Iterator<Item = Body> {
        self.spheres().map(|(at, radius)| Body {
            entity: self.id.0 | BODY,
            min: at.map(|part| part - radius),
            max: at.map(|part| part + radius),
            contents: Contents::SOLID,
        })
    }

    /// Whether the hull reaches into the box from `min` to `max`.
    pub fn is_in(&self, min: Vec3, max: Vec3) -> bool {
        let half = scale(sub(max, min), 0.5);
        let middle = add(min, half);
        let long = dot(half, half).sqrt();
        if !self.is_near(middle, long) {
            return false;
        }
        if self.vehicle.is_shaped() {
            // The sphere around the box, so that nobody is put into a wall.
            return self.vehicle.holds(self.inside(middle), long);
        }
        self.spheres().any(|(at, radius)| {
            let outside: Vec3 =
                std::array::from_fn(|axis| at[axis] - fclamp(at[axis], min[axis], max[axis]));
            dot(outside, outside) < radius * radius
        })
    }

    /// Whether a part of both hulls is at the same place. A ship in the hangar of a
    /// station does not touch it, although the hangar is among the station's
    /// spheres.
    pub fn touches(&self, other: &Self) -> bool {
        if !self.is_near(other.middle, other.vehicle.reach) {
            return false;
        }
        match (self.vehicle.is_shaped(), other.vehicle.is_shaped()) {
            (true, _) => self.holds(other),
            (false, true) => other.holds(self),
            (false, false) => self.holds(other) || other.holds(self),
        }
    }

    /// Where a sphere of `radius` on its way from `from` to `to` meets the hull.
    /// A sphere that is inside already is only kept from going in further.
    fn sweep(&self, from: Vec3, to: Vec3, radius: f32) -> Option<Touch> {
        let (middle, far) = around(from, to, radius);
        if !self.is_near(middle, far) {
            return None;
        }
        let met = (self.vehicle).met(self.inside(from), self.inside(to), radius)?;
        Some(Touch {
            fraction: met.fraction,
            normal: self.body.rot.turn_f32(met.normal),
            inside: false,
            entity: Some(self.id.0),
        })
    }
}

/// The middle of the way from `from` to `to`, and how far everything can be from it that a
/// sphere of `radius` meets on this way.
fn around(from: Vec3, to: Vec3, radius: f32) -> (Vec3, f32) {
    let half = scale(sub(to, from), 0.5);
    (add(from, half), dot(half, half).sqrt() + radius)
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
        && hull.spheres().all(|(at, radius)| {
            let ball = ball(radius);
            open(middle, at) && !world.sweep(at, at, &ball, STOPS_A_CRAFT).start_solid
        })
}

fn ball(radius: f32) -> Shape {
    Shape::Capsule(Capsule {
        center: [0.0; 3],
        radius,
        half_height: radius,
    })
}

/// Which crafts are held by which, by the rising number of the held one. A craft never runs
/// into what it takes along, such as a fighter at its dock port or on its deck.
#[derive(Default)]
pub(super) struct Carried(Vec<(SimId, SimId)>);

impl Carried {
    /// `held` names each craft that is held and the craft that holds it.
    pub fn of(held: impl Iterator<Item = (SimId, SimId)>) -> Self {
        let mut held: Vec<_> = held.collect();
        held.sort_unstable();
        Self(held)
    }

    /// Whether `craft` is `own`, or hangs on it through other crafts.
    fn is_part(&self, craft: SimId, own: SimId) -> bool {
        let mut at = craft;
        for _ in 0..=MAX_DEPTH {
            if at == own {
                return true;
            }
            match self.0.binary_search_by_key(&at, |(held, _)| *held) {
                Ok(nth) => at = self.0[nth].1,
                Err(_) => return false,
            }
        }
        false
    }
}

/// What is around the craft `own`.
pub(super) struct Around<'a> {
    world: &'a dyn CollisionWorld,
    hulls: &'a Hulls<'a>,
    carried: &'a Carried,
    own: SimId,
    /// Whether the craft flies.
    flies: bool,
    /// Where the craft is at the start of the tick.
    middle: Vec3,
    /// The places in `hulls` of the other crafts that have a part within `far_m`
    /// metres of `middle`.
    near: Vec<usize>,
    far_m: f32,
}

impl<'a> Around<'a> {
    /// The craft is `own`, one of `hulls`. It moves for `msec`.
    pub fn new(
        world: &'a dyn CollisionWorld,
        (hulls, carried): (&'a Hulls<'a>, &'a Carried),
        own: &Hull<'_>,
        flies: bool,
        msec: u32,
    ) -> Self {
        let speed = dot(own.body.vel, own.body.vel).sqrt();
        let far_m = own.vehicle.reach + speed * msec as f32 / 1_000.0 + NEAR_M;
        let mut near = hulls.near(own.middle, far_m);
        near.retain(|at| !carried.is_part(hulls.get(*at).id, own.id));
        Self {
            world,
            hulls,
            carried,
            own: own.id,
            flies,
            middle: own.middle,
            near,
            far_m,
        }
    }

    /// Whether everything within `radius` metres of `at` is no more than `far_m`
    /// metres away from the craft.
    fn is_known(&self, at: Vec3, radius: f32) -> bool {
        let way = sub(at, self.middle);
        dot(way, way).sqrt() + radius <= self.far_m
    }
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
        let sooner = |a: Touch, b: Touch| if b.fraction < a.fraction { b } else { a };
        if self.is_known(from, radius) && self.is_known(to, radius) {
            let near = self.near.iter().map(|at| self.hulls.get(*at));
            let met = near.filter_map(|hull| hull.sweep(from, to, radius));
            return met.chain(level).reduce(sooner);
        }
        let (middle, far) = around(from, to, radius);
        (self.hulls.near(middle, far).into_iter())
            .map(|at| self.hulls.get(at))
            .filter(|hull| !self.carried.is_part(hull.id, self.own))
            .filter_map(|hull| hull.sweep(from, to, radius))
            .chain(level)
            .reduce(sooner)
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

    fn is_craft(&self, entity: u32) -> bool {
        self.hulls.of(SimId(entity)).is_some()
    }

    fn reaches(&self, entity: u32, at: Vec3, radius: f32) -> bool {
        (self.hulls.of(SimId(entity)))
            .is_some_and(|hull| hull.vehicle.holds(hull.inside(at), radius))
    }

    fn moves(&self, entity: u32, at: Vec3) -> Vec3 {
        (self.hulls.of(SimId(entity))).map_or([0.0; 3], |hull| hull.moves(at))
    }

    fn is_clear(&self, at: Vec3, radius: f32) -> bool {
        let mut near = self.near.iter().map(|other| self.hulls.get(*other));
        self.world.is_empty()
            && self.is_known(at, radius)
            && !near.any(|hull| hull.is_near(at, radius))
    }
}
