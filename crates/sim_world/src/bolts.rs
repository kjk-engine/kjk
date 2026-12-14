//! Ballistic grenade flight and blast resolution shared by `combat_action`,
//! Classic grenades, and cutscene shots.

use collision::{Bodies, Body, CollisionWorld as _, Contents, Extents, UNIT};
use sim_core::SimId;

use crate::combat::damage::Source;
use crate::combat::{Hit, Missile, grenades};
use crate::level::CombatLevel;
use crate::math::{self, scale};
use crate::step::BODY;
use crate::world::{Reached, SHOT};

/// Advances a lobbed grenade or launched projectile by one step (`msec`),
/// tracing against the level and `bodies`. Returns the burst point in units
/// and any body struck directly when the projectile bursts.
#[inline]
pub fn lob(
    level: &CombatLevel,
    states: Option<&[u8]>,
    bolt: &mut Missile,
    bodies: &[Body],
    now: u64,
    msec: u32,
    book: &rules::RuleBook,
) -> Option<([f32; 3], Option<SimId>)> {
    let resting = bolt.lob.is_some_and(|lob| lob.resting);
    // A scene's flies to where it was thrown, as KOTOR's projectile moves to
    // its position on a timer (`CSWCProjectile::MoveProjectileToPosition`
    // traces nothing); a fight's bounces.
    if !resting && !bolt.scripted {
        let (from, to) = (bolt.at(now - u64::from(msec)), bolt.at(now));
        let half = bolt.half_size * UNIT;
        let extents = Extents {
            mins: [-half; 3],
            maxs: [half; 3],
        };
        let met = level.with(states, |world| {
            Bodies::new(world, bodies)
                .skipping(bolt.owner.0 | BODY)
                .trace(scale(from, UNIT), scale(to, UNIT), &extents, SHOT)
        });
        let at = scale(met.end, 1.0 / UNIT);
        if let Some(entity) = met.entity.filter(|entity| entity & BODY != 0) {
            // It bursts where the body stands, as KOTOR's grenade thrown at
            // a creature goes off at the creature's location. A rancor's box
            // is 14.5 m across, so a burst on its face would be farther than
            // the blast's 4 m from the rancor.
            let at = bodies
                .iter()
                .find(|body| body.entity == entity)
                .map_or(at, |body| {
                    let middle = |axis: usize| (body.min[axis] + body.max[axis]) * 0.5;
                    scale([middle(0), middle(1), body.min[2]], 1.0 / UNIT)
                });
            return Some((at, Some(SimId(entity & !BODY))));
        }
        let homing = bolt.lob.is_some_and(|lob| grenades::homing(lob.row));
        if met.hit() && homing {
            return Some((at, None));
        }
        if met.hit() {
            // Off the surface a little, so the next trace starts clear.
            let normal = met.plane.normal;
            let bounced = grenades::bounce_with_rules(bolt.velocity_at(now), normal, book);
            bolt.base = math::mad(at, 0.25, normal);
            bolt.from_ms = now;
            bolt.velocity = bounced.unwrap_or([0.0; 3]);
            if let (None, Some(lob)) = (bounced, bolt.lob.as_mut()) {
                lob.resting = true;
            }
        }
    }
    (now >= bolt.until_ms).then(|| (bolt.at(now), None))
}

/// Returns every entry in `reached` within blast radius of `at` (units) with
/// an unobstructed line to its chest, paired with the unit push direction.
#[inline]
pub fn caught_by_blast(
    level: &CombatLevel,
    states: Option<&[u8]>,
    reached: &[Reached],
    at: [f32; 3],
    book: &rules::RuleBook,
) -> Vec<(SimId, [f32; 3])> {
    // From a little above where it lies, so a floor does not hide it.
    let centre = [at[0], at[1], at[2] + 8.0];
    let radius = book.grenades.blast.radius_m / UNIT;
    reached
        .iter()
        .filter_map(
            |&Reached {
                 id: target,
                 chest,
                 bottom,
             }| {
                let nearest = [chest[0], chest[1], centre[2].clamp(bottom, chest[2])];
                if math::length(math::sub(nearest, centre)) > radius {
                    return None;
                }
                let mut away = math::sub(chest, centre);
                let clear = level.with(states, |world| {
                    world
                        .trace(
                            scale(centre, UNIT),
                            scale(chest, UNIT),
                            &Extents::POINT,
                            Contents::SOLID,
                        )
                        .fraction
                        >= 1.0
                });
                math::normalize(&mut away);
                clear.then_some((target, away))
            },
        )
        .collect()
}

/// Records blast hits on every target found by [`caught_by_blast`] at `at`.
#[inline]
pub fn blast(
    level: &CombatLevel,
    states: Option<&[u8]>,
    reached: &[Reached],
    bolt: &Missile,
    at: [f32; 3],
    hits: &mut Vec<Hit>,
    book: &rules::RuleBook,
) {
    let Some(lob) = bolt.lob else {
        return;
    };
    for (target, direction) in caught_by_blast(level, states, reached, at, book) {
        hits.push(Hit {
            attacker: bolt.owner,
            target,
            source: Source::Blast { row: lob.row },
            point: None,
            direction: Some(direction),
        });
    }
}
