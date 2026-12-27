//! Floor and clearance checks for targeted and nearby Sandbox spawns.
/// Place an NPC only where the crosshair ray actually meets a floor.
pub fn crosshair_floor(
    world: &dyn collision::CollisionWorld,
    body: &crate::motion::MotionState,
    book: &rules::RuleBook,
) -> Option<[f32; 3]> {
    use crate::math::{angle_vectors, mad, scale};
    use collision::{Contents, Extents, UNIT};

    let start = scale(crate::combat::mind::crosshair(body), UNIT);
    let (forward, ..) = angle_vectors(body.view);
    let hit = world.trace(
        start,
        mad(start, book.interaction.sandbox.tool_reach, forward),
        &Extents::POINT,
        Contents::SOLID,
    );
    (hit.hit() && !hit.start_solid && hit.plane.normal[2] >= book.movement.ground.walkable_normal_z)
        .then_some(hit.end)
}

/// Validate a whole body at a picked floor point (metres). Return the
/// standing origin in motion units, keeping the horizontal aim unchanged.
/// Each occupied origin is in motion units with its radius in metres.
pub fn standing_position(
    world: &dyn collision::CollisionWorld,
    floor: [f32; 3],
    personal_space: f32,
    stood: &[([f32; 3], f32)],
    book: &rules::RuleBook,
) -> Option<[f32; 3]> {
    use crate::math::scale;
    let mut origin = scale(floor, 1.0 / collision::UNIT);
    origin[2] += collision::CONTACT_GAP / collision::UNIT - crate::motion::SOLE_Z;
    let space = crate::world::strikes::humanoid_space_with_rules(personal_space, book);
    let shape = standing_shape(space, book);
    let fit = if world.fits(
        scale(origin, collision::UNIT),
        &shape,
        collision::Contents::PLAYER_SOLID,
    ) {
        Some(origin)
    } else {
        let point = scale(origin, collision::UNIT);
        // A point ray can hit a sloping floor below the outer edge
        // of a standing body. Settle the whole body at the same XY,
        // from no more than one normal step above that hit.
        let mut raised = point;
        raised[2] += book.movement.body.step_height * collision::UNIT;
        if !world.fits(raised, &shape, collision::Contents::PLAYER_SOLID) {
            return None;
        }
        let hit = world.sweep(raised, point, &shape, collision::Contents::PLAYER_SOLID);
        (!hit.start_solid
            && hit.hit()
            && hit.plane.normal[2] >= book.movement.ground.walkable_normal_z
            && world.fits(hit.end, &shape, collision::Contents::PLAYER_SOLID))
        .then(|| scale(hit.end, 1.0 / collision::UNIT))
    };
    fit.filter(|origin| {
        stood.iter().all(|(other, theirs)| {
            let delta = crate::math::sub(*origin, *other);
            delta[2].abs() >= crate::motion::STAND_HEIGHT - crate::motion::SOLE_Z
                || crate::math::flat_length(delta) * collision::UNIT >= space + theirs
        })
    })
}

/// Collision footprint shared by crosshair and nearby Sandbox spawns.
pub(crate) fn standing_shape(space: f32, book: &rules::RuleBook) -> collision::Shape {
    use crate::math::DetFloat as _;
    let mut bounds = collision::player::body_extents(book, crate::motion::STAND_HEIGHT);
    let radius = bounds.maxs[0].fmax(space);
    for axis in 0..2 {
        bounds.mins[axis] = -radius;
        bounds.maxs[axis] = radius;
    }
    collision::Shape::Upright(bounds)
}

/// Only remember a flight recovery point above walkable ground with room
/// for the player's current stance.
pub(crate) fn safe_exit(
    world: &dyn collision::CollisionWorld,
    body: &crate::motion::MotionState,
    book: &rules::RuleBook,
) -> bool {
    use collision::{Contents, Extents, Shape, UNIT};
    let at = crate::math::scale(body.origin, UNIT);
    let mut below = at;
    below[2] -= book.interaction.sandbox.tool_reach;
    let ground = world.trace(at, below, &Extents::POINT, Contents::SOLID);
    ground.hit()
        && !ground.start_solid
        && ground.plane.normal[2] >= book.movement.ground.walkable_normal_z
        && world.fits(
            at,
            &Shape::Upright(crate::motion::body_box(body.maxs_z)),
            Contents::PLAYER_SOLID,
        )
}
