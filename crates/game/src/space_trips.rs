//! Where the ship of the player can go, for the keys of its pilot (`vehicle_use`).
//!
//! The list comes from the records of the star systems. The host decides whether the ship can
//! really go there, and it tells the pilot why not.

use sim::action::{Goal, TravelOrder};
use sim::travel::Travel;
use sim::{InGalaxy, InternId, Level};
use space_api::{Place, PlaceKind, Spot, UniverseCatalog};

/// So many star systems are offered for a jump. A galaxy that a generator makes has thousands.
const JUMPS: usize = 20;

/// The orders that the pilot can choose from in the level `level`, in the order in which the
/// keys go through them. `place` is where the ship is in the galaxy, and `travel` how it
/// travels now.
///
/// - A ship that prepares for a flight or flies fast can stop. So can one that waits above an area
///   and cannot land. This needs the time, so `vehicle_use` offers it.
/// - A ship in an area can take off, and so can one that the story of the game has at a site.
/// - A ship in a star system can land on the nearest body or station, fly fast to every place
///   of the system, the nearest one first, or straight ahead.
/// - A ship in space can jump to the nearest [`JUMPS`] other star systems, the nearest one
///   first.
pub fn choices(level: &Level, place: &InGalaxy, travel: Option<&Travel>) -> Vec<TravelOrder> {
    if let Some(orders) = without_place(level, travel) {
        return orders;
    }
    let stars = level.universe();
    let goals: Vec<Goal> = match place.spot {
        None => Vec::new(),
        Some(Spot::In { system, at_mm }) => {
            let near = nearest_first(stars, system, at_mm, place.galaxy_ms);
            let nearest = near.first().copied();
            let sites = nearest.into_iter().flat_map(|near| stars.sites_of(near));
            let lands = sites.filter(|site| !site.record.landings.is_empty());
            (lands.map(|site| Goal::Land(site.id)))
                .chain(near.iter().map(|to| Goal::Cruise(Some(*to))))
                .chain([Goal::Cruise(None)])
                .collect()
        }
        Some(Spot::Between(_)) => Vec::new(),
    };
    let jumps = place.spot.into_iter().flat_map(|from| jumps(stars, from));
    goals
        .into_iter()
        .chain(jumps)
        .map(TravelOrder::Go)
        .collect()
}

/// The orders of [`choices`] when they do not depend on where the ship is in the galaxy. The host
/// tells the players the place only after the first take-off. Until then a ship can only take off,
/// or stop again.
pub fn without_place(level: &Level, travel: Option<&Travel>) -> Option<Vec<TravelOrder>> {
    match travel {
        Some(Travel::Charging { .. } | Travel::Cruise(_)) => return Some(vec![TravelOrder::Stop]),
        Some(Travel::Jump(_) | Travel::Descent(_)) => return Some(Vec::new()),
        Some(Travel::Moored(_)) => return Some(vec![TravelOrder::Go(Goal::Launch)]),
        None => {}
    }
    let is_area = !level.is_open_space() && level.universe().landable_in(level.name()).is_some();
    is_area.then(|| vec![TravelOrder::Go(Goal::Launch)])
}

/// The jumps to other star systems from `from`.
fn jumps(stars: &UniverseCatalog, from: Spot) -> Vec<Goal> {
    let Some(at) = from.galaxy_km(stars) else {
        return Vec::new();
    };
    let own = match from {
        Spot::In { system, .. } => Some(system),
        Spot::Between(_) => None,
    };
    let mut systems: Vec<(f64, InternId)> = (stars.systems())
        .filter(|system| Some(system.id) != own)
        .filter_map(|system| {
            let far = distance(at, system.record.galaxy_km);
            Some((far, stars.arrival_at(system.id)?))
        })
        .collect();
    systems.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let nearest = systems.into_iter().take(JUMPS);
    nearest.map(|(_, to)| Goal::Jump(to)).collect()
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
            // From the surface, so that a moon does not count as nearer than the planet
            // over whose ground the ship flies.
            let surface = match place.kind {
                PlaceKind::Body(_) => stars.radius_mm(place.id) as f64,
                PlaceKind::Station | PlaceKind::Poi => 0.0,
            };
            Some((distance(there, at_mm) - surface, place.id))
        })
        .collect();
    places.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    places.into_iter().map(|(_, id)| id).collect()
}

fn distance(from: [i64; 3], to: [i64; 3]) -> f64 {
    let way = from.iter().zip(&to).map(|(a, b)| *a as f64 - *b as f64);
    way.map(|part| part * part).sum::<f64>().sqrt()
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
