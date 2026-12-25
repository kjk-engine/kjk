//! The drawn points that lead, and the points that go along with them.
//!
//! A garment can have thousands of drawn points, but the body below them is smooth. So only
//! some of the points are tested against the body one by one. Each of the others lies between
//! up to four leading points, and it moves as they do, with weights that never change. The
//! time for the tests then depends on the size of the garment and not on the number of its
//! points.

use std::collections::HashMap;

use glam::{Vec2, Vec3};

use super::cut::cube;

/// The distance between the leading points, in metres.
pub(super) const LEAD: f32 = 0.014;

/// A drawn point at rest.
#[derive(Debug, Clone, Copy)]
pub(super) struct Spot {
    pub place: Vec3,
    pub normal: Vec3,
    /// The guide point that carries it most, and its place on the guide.
    pub main: (u16, Vec3),
}

/// The leading points that one point goes along with, as places in the same list, and how much
/// each of them counts.
pub(super) type Follows = ([u32; 4], [f32; 4]);

impl Spot {
    /// Whether another point less than `far` away lies in the same layer of cloth.
    fn beside(&self, other: &Spot, far: f32) -> bool {
        let way = other.place - self.place;
        let long = way.length_squared();
        // Between two points of a round piece of cloth, the way is square to the mean normal.
        long < far * far
            && self.normal.dot(other.normal) > 0.5
            && (0.5 * way.dot(self.normal + other.normal)).abs() < 0.0012 + 0.1 * long.sqrt()
    }
}

/// Chooses the leading points among the `spots`, and finds what each point goes along with.
/// Around each of them the leading points stand `rarer` times as far apart as `LEAD`.
/// `order` has all of the spots, and the first ones are chosen first. `joined` tells whether
/// two places on the guide hang together. A leading point goes along with itself.
pub(super) fn lead(
    spots: &[Spot],
    rarer: &[f32],
    order: &[u32],
    joined: impl Fn((u16, Vec3), (u16, Vec3)) -> bool,
) -> Vec<Follows> {
    /// A point goes along with leading points up to this far away, in metres.
    const FAR: f32 = 2.0 * LEAD;
    let most = FAR * rarer.iter().copied().fold(1.0, f32::max);
    let cell = |p: Vec3| (p / most).floor().as_ivec3().to_array();
    let mut leads: HashMap<[i32; 3], Vec<u32>> = HashMap::new();
    let near = |leads: &HashMap<[i32; 3], Vec<u32>>, own: &Spot, far: f32| {
        let mut list: Vec<(f32, u32)> = cube(cell(own.place))
            .filter_map(|key| leads.get(&key))
            .flatten()
            .map(|&k| (&spots[k as usize], k))
            .filter(|(spot, _)| own.beside(spot, far) && joined(own.main, spot.main))
            .map(|(spot, k)| (own.place.distance_squared(spot.place), k))
            .collect();
        list.sort_by(|a, b| a.0.total_cmp(&b.0));
        list
    };
    for &k in order {
        let spot = &spots[k as usize];
        if near(&leads, spot, LEAD * rarer[k as usize]).is_empty() {
            leads.entry(cell(spot.place)).or_default().push(k);
        }
    }
    (spots.iter().enumerate())
        .map(|(k, spot)| {
            let list = near(&leads, spot, FAR * rarer[k]);
            let own = k as u32;
            let (mut links, mut weights) = ([own; 4], [1.0, 0.0, 0.0, 0.0]);
            if list.first().is_none_or(|first| first.1 == own) {
                return (links, weights);
            }
            let list = &list[..list.len().min(4)];
            for (link, (_, k)) in links.iter_mut().zip(list) {
                *link = *k;
            }
            // The places of the leading points as seen from this one, along the cloth.
            let (x, y) = spot.normal.any_orthonormal_pair();
            let ways: Vec<Vec2> = (list.iter())
                .map(|(_, k)| spots[*k as usize].place - spot.place)
                .map(|way| Vec2::new(way.dot(x), way.dot(y)))
                .collect();
            weights = shares(&ways);
            (links, weights)
        })
        .collect()
}

/// How much each of up to four places counts at the origin. The closest ones count most. A
/// movement that changes evenly over the places arrives at the origin as it is there.
fn shares(ways: &[Vec2]) -> [f32; 4] {
    // The smallest numbers `g * (a + b * way)` that add up to 1 and whose mean place is the
    // origin, where `g` falls with the square of the distance.
    let near = |way: &Vec2| 1.0 / (way.length_squared() + 1e-7);
    let (mut mean, mut xx, mut xy, mut yy) = (Vec2::ZERO, 0.0, 0.0, 0.0);
    for way in ways {
        let g = near(way);
        mean += *way * g;
        xx += way.x * way.x * g;
        xy += way.x * way.y * g;
        yy += way.y * way.y * g;
    }
    // Places in one line say nothing about the other direction.
    let least = 0.02 * (xx + yy) + 1e-9;
    let (xx, yy) = (xx + least, yy + least);
    let whole = (xx * yy - xy * xy).max(1e-12);
    let b = -Vec2::new(yy * mean.x - xy * mean.y, xx * mean.y - xy * mean.x) / whole;
    let mut shares = [0.0; 4];
    for (share, way) in shares.iter_mut().zip(ways) {
        *share = (near(way) * (1.0 + b.dot(*way))).max(0.0);
    }
    let all = shares.iter().sum::<f32>();
    if all <= 0.0 {
        return [1.0, 0.0, 0.0, 0.0];
    }
    shares.map(|share| share / all)
}
