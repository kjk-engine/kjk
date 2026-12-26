//! Where the ship of the player can go, for the keys of its pilot (`vehicle_use`).
//!
//! The list comes from the records of the star systems. The host decides whether the ship can
//! really go there, and it tells the pilot why not.

use sim::action::{Goal, TravelOrder};
use sim::travel::Travel;
use sim::{InGalaxy, InternId, Level};
use space_api::{Place, PlaceKind, Spot, UniverseCatalog};

/// The orders that the pilot can choose from in the level `level`, in the order in which the
/// keys go through them. `place` is where the ship is in the galaxy, and `travel` how it
/// travels now.
///
/// - A ship that prepares for a flight or flies fast can stop.
/// - A ship in an area can take off.
/// - A ship in a star system can land on the nearest body or station, fly fast to every place
///   of the system, the nearest one first, or straight ahead, and jump along the lanes.
/// - A ship between the stars can jump to every star system.
pub fn choices(level: &Level, place: &InGalaxy, travel: Option<&Travel>) -> Vec<TravelOrder> {
    let stars = level.universe();
    match travel {
        Some(Travel::Charging { .. } | Travel::Cruise(_)) => return vec![TravelOrder::Stop],
        Some(Travel::Jump(_) | Travel::Descent(_)) => return Vec::new(),
        None => {}
    }
    if !level.is_open_space() && stars.landable_in(level.name()).is_some() {
        return vec![TravelOrder::Go(Goal::Launch)];
    }
    let goals: Vec<Goal> = match place.spot {
        None => Vec::new(),
        Some(Spot::In { system, at_mm }) => {
            let near = nearest_first(stars, system, at_mm, place.galaxy_ms);
            let nearest = near.first().copied();
            let sites = nearest.into_iter().flat_map(|near| stars.sites_of(near));
            let lands = sites.filter(|site| !site.record.landings.is_empty());
            let lanes = stars.lanes_from(system).map(|(_, to)| to);
            (lands.map(|site| Goal::Land(site.id)))
                .chain(near.iter().map(|to| Goal::Cruise(Some(*to))))
                .chain([Goal::Cruise(None)])
                .chain(jumps(stars, lanes))
                .collect()
        }
        Some(Spot::Between(_)) => jumps(stars, stars.systems().map(|system| system.id)).collect(),
    };
    goals.into_iter().map(TravelOrder::Go).collect()
}

fn jumps(
    stars: &UniverseCatalog,
    systems: impl Iterator<Item = InternId>,
) -> impl Iterator<Item = Goal> {
    systems
        .filter_map(|to| stars.arrival_at(to))
        .map(Goal::Jump)
}

/// The places of `system` that a ship can fly to, the nearest to `at_mm` first.
fn nearest_first(
    stars: &UniverseCatalog,
    system: InternId,
    at_mm: [i64; 3],
    galaxy_ms: u64,
) -> Vec<InternId> {
    // A belt and a ring have no arrival.
    let is_goal = |place: &&Place| stars.arrival_at(place.id) == Some(place.id);
    let mut places: Vec<(f64, InternId)> = (stars.system(system).into_iter())
        .flat_map(|system| &system.places)
        .filter_map(|id| stars.place(*id))
        .filter(is_goal)
        .filter_map(|place| {
            let there = stars.place_mm(place.id, galaxy_ms)?;
            let way: [f64; 3] = std::array::from_fn(|axis| there[axis] as f64 - at_mm[axis] as f64);
            // From the surface, so that a moon does not count as nearer than the planet
            // over whose ground the ship flies.
            let surface = match place.kind {
                PlaceKind::Body(_) => stars.radius_mm(place.id) as f64,
                PlaceKind::Station | PlaceKind::Poi => 0.0,
            };
            let far = way.iter().map(|part| part * part).sum::<f64>().sqrt();
            Some((far - surface, place.id))
        })
        .collect();
    places.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    places.into_iter().map(|(_, id)| id).collect()
}

/// The next choice in the direction `step`. Before the first one and after the last one the
/// pilot has chosen nothing.
pub fn turned(
    choices: &[TravelOrder],
    chosen: Option<TravelOrder>,
    step: i8,
) -> Option<TravelOrder> {
    let now = chosen.and_then(|chosen| choices.iter().position(|own| *own == chosen));
    let next = match (now, step) {
        (_, 0) => now,
        (None, 1..) => Some(0),
        (None, _) => choices.len().checked_sub(1),
        (Some(now), 1..) => Some(now + 1),
        (Some(now), _) => now.checked_sub(1),
    };
    choices.get(next?).copied()
}
