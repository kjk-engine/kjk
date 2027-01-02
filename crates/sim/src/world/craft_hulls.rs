//! The hulls of all crafts of a cell, sorted so that a craft quickly finds the ones
//! around it.
//!
//! In every tick each craft asks which other hulls are close to it. In a battle of 300
//! crafts a test of every pair would be 90,000 tests. Here the hulls stand in rows along an
//! axis, and a craft tests only those that are close to it on this axis.

use std::cmp::Ordering;

use sim_core::SimId;
use sim_core::math::Vec3;

use super::craft_around::{Hull, room};

/// How much further a row is searched than the exact test of a hull goes, as a share. It is
/// more than the rounding of that test, so the search misses nothing.
const SPARE: f64 = 1.0e-6;

/// Hulls of about the same size. A station is not in the same row as a fighter, so its size
/// does not make the search for fighters longer.
struct Row {
    /// The size class of the hulls ([`class`]).
    class: u32,
    /// The longest reach among them, in metres.
    reach: f32,
    /// The axis that the row is sorted along. The hulls are spread out most on it.
    axis: usize,
    /// The place of each hull on the axis and its number in the list, by rising place.
    places: Vec<(f32, u32)>,
}

/// The size class of a hull with this `reach`. The reach of the largest one of a class is at
/// most twice that of the smallest one.
const fn class(reach: f32) -> u32 {
    const BITS_OF_FRACTION: u32 = f32::MANTISSA_DIGITS - 1;
    reach.to_bits() >> BITS_OF_FRACTION
}

fn order(a: &(f32, u32), b: &(f32, u32)) -> Ordering {
    a.0.total_cmp(&b.0).then(a.1.cmp(&b.1))
}

/// The axis on which `places` are spread out most.
fn widest(places: &[Vec3]) -> usize {
    let count = places.len().max(1) as f64;
    let spread = |axis: usize| {
        let along = || places.iter().map(|at| f64::from(at[axis]));
        let middle = along().sum::<f64>() / count;
        along().map(|at| (at - middle) * (at - middle)).sum::<f64>()
    };
    let [x, y, z] = [spread(0), spread(1), spread(2)];
    if x >= y && x >= z {
        0
    } else if y >= z {
        1
    } else {
        2
    }
}

impl Row {
    fn new(class: u32, hulls: &[(u32, &Hull<'_>)]) -> Self {
        let middles: Vec<Vec3> = hulls.iter().map(|(_, hull)| hull.middle()).collect();
        let axis = widest(&middles);
        let mut places: Vec<(f32, u32)> = (hulls.iter().zip(&middles))
            .map(|((nth, _), middle)| (middle[axis], *nth))
            .collect();
        places.sort_unstable_by(order);
        Self {
            class,
            reach: (hulls.iter()).fold(0.0, |most, (_, hull)| {
                sim_core::math::fmax(most, hull.reach())
            }),
            axis,
            places,
        }
    }

    /// The numbers of the hulls that can have a part within `far` metres of `at`.
    fn around(&self, at: Vec3, far: f32) -> impl Iterator<Item = usize> + '_ {
        let middle = f64::from(at[self.axis]);
        let far = f64::from(room(far, self.reach)) * (1.0 + SPARE);
        let first = (self.places).partition_point(|(place, _)| f64::from(*place) < middle - far);
        (self.places[first..].iter())
            .take_while(move |(place, _)| f64::from(*place) <= middle + far)
            .map(|(_, nth)| *nth as usize)
    }

    /// The hull with the number `nth` went from one place on the axis to another one.
    fn moved(&mut self, nth: u32, [from, to]: [f32; 2]) {
        let Ok(mut at) = (self.places).binary_search_by(|own| order(own, &(from, nth))) else {
            return;
        };
        self.places[at].0 = to;
        let is_after = |places: &[(f32, u32)], a: usize, b: usize| {
            order(&places[a], &places[b]) == Ordering::Greater
        };
        // A craft passes only a few others in a tick.
        while at + 1 < self.places.len() && is_after(&self.places, at, at + 1) {
            self.places.swap(at, at + 1);
            at += 1;
        }
        while at > 0 && is_after(&self.places, at - 1, at) {
            self.places.swap(at - 1, at);
            at -= 1;
        }
    }
}

/// The hulls of a cell by rising number of their crafts.
pub(super) struct Hulls<'a> {
    list: Vec<Hull<'a>>,
    rows: Vec<Row>,
}

impl<'a> Hulls<'a> {
    /// `list` has to be by rising number.
    pub fn new(list: Vec<Hull<'a>>) -> Self {
        let mut classes: Vec<u32> = list.iter().map(|hull| class(hull.reach())).collect();
        classes.sort_unstable();
        classes.dedup();
        let rows = (classes.into_iter())
            .map(|own| {
                let hulls: Vec<(u32, &Hull<'_>)> = (0..)
                    .zip(&list)
                    .filter(|(_, hull)| class(hull.reach()) == own)
                    .collect();
                Row::new(own, &hulls)
            })
            .collect();
        Self { list, rows }
    }

    pub fn get(&self, nth: usize) -> &Hull<'a> {
        &self.list[nth]
    }

    /// The hull of the craft `id`, if that one has a hull.
    pub fn of(&self, id: SimId) -> Option<&Hull<'a>> {
        Some(&self.list[self.place_of(id).ok()?])
    }

    /// The places in the list of the hulls that can have a part within `far` metres of `at`,
    /// by rising number.
    pub fn near(&self, at: Vec3, far: f32) -> Vec<usize> {
        let mut near: Vec<usize> = (self.rows.iter())
            .flat_map(|row| row.around(at, far))
            .filter(|nth| self.list[*nth].is_near(at, far))
            .collect();
        near.sort_unstable();
        near
    }

    /// The craft of `hull` moved. A craft that is not in the list stays out of it.
    pub fn put(&mut self, hull: Hull<'a>) {
        let Ok(at) = self.place_of(hull.id) else {
            return;
        };
        let (from, to) = (self.list[at].middle(), hull.middle());
        let own = class(hull.reach());
        if let Some(row) = self.rows.iter_mut().find(|row| row.class == own) {
            row.moved(at as u32, [from[row.axis], to[row.axis]]);
        }
        self.list[at] = hull;
    }

    fn place_of(&self, id: SimId) -> Result<usize, usize> {
        self.list.binary_search_by_key(&id, |hull| hull.id)
    }
}

/// The checks of `large battles` in `vehicle_probes`.
#[cfg(feature = "probes")]
pub mod probes {
    use sim_core::{CraftPos, DetQuat, SimRng};
    use sim_world::craft::RigidState;
    use vehicle_api::VehicleCatalog;

    use super::*;

    /// How the hulls of a case are spread out along each axis, in metres.
    const SPREADS: [[u32; 3]; 5] = [
        [6_000, 6_000, 6_000],
        // Two lines and a plane, so that each axis is the widest one once.
        [9_000, 1, 1],
        [1, 9_000, 1],
        [50, 50, 9_000],
        // All of them are at the same place.
        [1, 1, 1],
    ];

    /// A place within half of `spread` around the middle of the cell, in metres.
    fn place(dice: &mut SimRng, spread: [u32; 3]) -> [f64; 3] {
        spread.map(|wide| f64::from(dice.below(wide * 8)) / 8.0 - f64::from(wide) / 2.0)
    }

    /// The rows find the same hulls as a test of every hull does, also after crafts moved.
    /// `catalog` has the vehicles. Returns how many hulls were tested and how many of them were
    /// close.
    pub fn rows_find_what_is_close(catalog: &VehicleCatalog) -> Result<[usize; 2], String> {
        let vehicles: Vec<_> = catalog.vehicles().filter(|own| own.is_solid()).collect();
        let mut dice = SimRng::new(1_387, 0);
        let mut found = [0; 2];
        for spread in SPREADS {
            for count in [0, 1, 2, 90] {
                let hull = |nth: u32, at: [f64; 3]| {
                    let vehicle = vehicles[nth as usize % vehicles.len()];
                    let at = CraftPos::from_metres(at).ok_or("a place is out of reach")?;
                    let body = RigidState::at(at, DetQuat::IDENTITY);
                    Ok::<_, String>(Hull::of(SimId(nth), vehicle, &body))
                };
                let list = (0..count).map(|nth| hull(nth, place(&mut dice, spread)));
                let mut hulls = Hulls::new(list.collect::<Result<_, _>>()?);
                for round in 0..200_u32 {
                    let at = place(&mut dice, spread).map(|part| part as f32);
                    let far = [0.0, 20.0, 300.0, 20_000.0][round as usize % 4];
                    let near = hulls.near(at, far);
                    let every: Vec<usize> = (0..hulls.list.len())
                        .filter(|nth| hulls.list[*nth].is_near(at, far))
                        .collect();
                    if near != every {
                        return Err(format!(
                            "{count} hulls spread over {spread:?} m: within {far} m of {at:?} are {every:?}, and the rows found {near:?}"
                        ));
                    }
                    found[0] += hulls.list.len();
                    found[1] += near.len();
                    if count > 0 {
                        // Most crafts move a little, and some jump to another place.
                        let nth = dice.below(count);
                        let mut to = place(&mut dice, spread);
                        if round % 5 != 0 {
                            let from = hulls.list[nth as usize].middle();
                            to = std::array::from_fn(|axis| {
                                f64::from(from[axis]) + to[axis] / f64::from(spread[axis])
                            });
                        }
                        hulls.put(hull(nth, to)?);
                    }
                }
            }
        }
        Ok(found)
    }
}
