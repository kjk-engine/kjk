//! `GetFirstObjectInShape` and `GetNextObjectInShape` as KOTOR and KOTOR 2
//! answer them. A cast in Classic combat finds its targets here
//! (`CastDelivery::Script`), and so does a search that goes on from
//! `GetFirstObjectInArea` (`Engine::shape_from_area`).
//!
//! Both games walk the area's objects in the order of their X coordinate and
//! return each one that has the asked type and stands in the shape. They
//! measure to an object's position, which is at a creature's feet. They
//! ignore the routine's line of sight argument. They leave out neither the
//! caster nor the dead, because the scripts do that themselves.

use std::cmp::Ordering;

use super::{Library, Thing};
use crate::math::{self, DetFloat as _, Vec3};
use script_ncs::vm::ObjectId;

/// The shapes a script may name (`SHAPE_*`). Both games take any other
/// number for a sphere.
enum Kind {
    /// A straight line from the caller toward the place.
    SpellCylinder,
    /// A cone from the given origin toward the place.
    Cone,
    Cube,
    /// A cone from the caller toward the place.
    SpellCone,
    Sphere,
}

/// The order of an area's objects in both games: by X coordinate, then by id.
pub(super) fn x_order(a: &Thing, b: &Thing) -> Ordering {
    by_x((a.position[0], a.id), (b.position[0], b.id))
}

fn by_x(a: (f32, ObjectId), b: (f32, ObjectId)) -> Ordering {
    a.0.total_cmp(&b.0).then(a.1.cmp(&b.1))
}

/// The `things` in that order (`GetFirstObjectInArea`).
pub(super) fn along_x<'t>(things: impl Iterator<Item = &'t Thing>) -> Vec<ObjectId> {
    let mut found: Vec<&Thing> = things.collect();
    found.sort_by(|a, b| x_order(a, b));
    found.into_iter().map(|thing| thing.id).collect()
}

/// What a script asks for: a shape of `size` metres at the place `at`.
pub struct Shape<'a> {
    kind: Kind,
    size: f32,
    at: Vec3,
    /// Where a line or a cone starts.
    origin: Vec3,
    rules: &'a rules::ScriptsShapesRules,
}

/// `v` at length 1. Both games answer +X for a vector of no length.
fn unit(mut v: Vec3) -> Vec3 {
    if math::normalize(&mut v) == 0.0 {
        [1.0, 0.0, 0.0]
    } else {
        v
    }
}

fn squared(v: Vec3) -> f32 {
    math::dot(v, v)
}

impl<'a> Shape<'a> {
    /// The shape number `shape`. A line and `SHAPE_SPELLCONE` start at the
    /// `caller`, and `SHAPE_CONE` starts at the `given` origin.
    pub fn new(
        library: &Library,
        shape: i32,
        size: f32,
        at: Vec3,
        (caller, given): (Vec3, Vec3),
        book: &'a rules::RuleBook,
    ) -> Shape<'a> {
        let named = |name: &str| library.constant(name) == Some(shape);
        let (kind, origin) = if named("SHAPE_SPELLCYLINDER") {
            (Kind::SpellCylinder, caller)
        } else if named("SHAPE_CONE") {
            (Kind::Cone, given)
        } else if named("SHAPE_CUBE") {
            (Kind::Cube, at)
        } else if named("SHAPE_SPELLCONE") {
            (Kind::SpellCone, caller)
        } else {
            (Kind::Sphere, at)
        };
        Shape {
            kind,
            size,
            at,
            origin,
            rules: &book.scripts.shapes,
        }
    }

    /// The least and the greatest X coordinate the search looks at.
    fn span(&self) -> (f32, f32) {
        let (near, far, beside) = match self.kind {
            Kind::Cube | Kind::Sphere => (self.at[0], self.at[0], self.size),
            Kind::Cone | Kind::SpellCone => (self.origin[0], self.at[0], self.size),
            Kind::SpellCylinder => {
                let along = unit(math::sub(self.at, self.origin));
                (
                    self.origin[0],
                    self.origin[0] + along[0] * self.size,
                    along[1].abs() * self.rules.line_half_width,
                )
            }
        };
        (near.fmin(far) - beside, near.fmax(far) + beside)
    }

    /// Whether the shape holds a thing that stands at `p`.
    pub fn holds(&self, p: Vec3) -> bool {
        let (least, most) = self.span();
        if p[0] < least || p[0] > most {
            return false;
        }
        let size = self.size * self.size;
        let from_at = math::sub(p, self.at);
        let axis = math::sub(self.at, self.origin);
        let along = unit(axis);
        let from_origin = math::sub(p, self.origin);
        // How far in front it stands, and how far from the axis.
        let ahead = math::dot(from_origin, along);
        let on_axis = math::add(self.origin, math::scale(along, ahead));
        let aside = squared(math::sub(p, on_axis));
        let facing = math::dot(along, unit(from_origin));
        match self.kind {
            Kind::Sphere => squared(from_at) <= size,
            Kind::Cube => from_at.iter().all(|v| v.abs() <= self.size),
            Kind::SpellCylinder => {
                let half_width = self.rules.line_half_width;
                squared(from_origin) <= size && facing >= 0.0 && aside <= half_width * half_width
            }
            Kind::SpellCone => facing >= self.rules.cone_cosine && ahead * ahead <= size,
            // Both games widen this cone by the distance of the point on the
            // axis from the area's zero point, not from the cone's origin.
            // A cone of no length contains nothing.
            Kind::Cone => {
                let long = math::length(axis);
                let width = math::length(on_axis) * self.size;
                facing > 0.0 && long > 0.0 && width * width >= aside * long * long
            }
        }
    }

    /// The `things` in the shape in the order both games find them: by X
    /// coordinate, then by id.
    pub(super) fn of<'t>(&self, things: impl Iterator<Item = &'t Thing>) -> Vec<ObjectId> {
        self.sorted(things.map(|thing| (thing.feet(), thing.id)))
    }

    /// `of`, for things given as their places and ids.
    pub fn sorted(&self, things: impl IntoIterator<Item = (Vec3, ObjectId)>) -> Vec<ObjectId> {
        let mut found: Vec<(f32, ObjectId)> = things
            .into_iter()
            .filter(|(at, _)| self.holds(*at))
            .map(|(at, id)| (at[0], id))
            .collect();
        found.sort_by(|a, b| by_x(*a, *b));
        found.into_iter().map(|(_, id)| id).collect()
    }
}
