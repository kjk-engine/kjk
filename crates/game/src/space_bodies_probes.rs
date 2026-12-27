//! Checks of the bodies in the sky of open space.

use sim::DetQuat;
use sim::probe::{Checks, check};
use space_api::PlaceKind;

use super::*;
use crate::space_sky::Sky;
use crate::surface::Surface;

/// How many directions along each edge of a side of the sky are compared.
const LOOKS: usize = 160;

/// How many frames a flight has here.
const FRAMES: i64 = 1_200;

/// The star system of the station `station`, and a flight in it. The flight goes from the station
/// to near the planet that is the nearest one.
struct Flight {
    system: InternId,
    from: [i64; 3],
    to: [i64; 3],
    planet: [i64; 3],
    /// How high the station is above the nearest body, in millimetres.
    near: f64,
}

impl Flight {
    fn new(universe: &UniverseCatalog, station: InternId) -> Result<Self, String> {
        let system = (universe.place(station).ok_or("there is no station")?).system;
        let from = (universe.place_mm(station, 0)).ok_or("the station is nowhere")?;
        let away = |at: [i64; 3]| -> [f64; 3] {
            std::array::from_fn(|axis| (from[axis] - at[axis]) as f64)
        };
        let long = |way: [f64; 3]| way.iter().map(|part| part * part).sum::<f64>().sqrt();
        let known = universe.system(system).ok_or("there is no system")?;
        let planets = known.places.iter().filter(|id| {
            let kind = universe.place(**id).map(|place| place.kind);
            matches!(
                kind,
                Some(PlaceKind::Body(space_api::records::BodyKind::Planet))
            )
        });
        let planets = planets.filter_map(|id| {
            let at = universe.place_mm(*id, 0)?;
            let radius_mm = universe.body(*id)?.record.radius_km * 1e6;
            Some((at, radius_mm))
        });
        // The planet that the station goes round is too near for a flight.
        let mut planets: Vec<_> = planets
            .filter(|(at, radius_mm)| long(away(*at)) > radius_mm * 50.0)
            .collect();
        planets.sort_by(|(one, _), (other, _)| long(away(*one)).total_cmp(&long(away(*other))));
        let (at, radius_mm) = planets.first().ok_or("there is no other planet")?;
        let (way, far) = (away(*at), long(away(*at)));
        let heights = known.places.iter().filter_map(|id| {
            let radius_mm = universe.body(*id)?.record.radius_km * 1e6;
            Some(long(away(universe.place_mm(*id, 0)?)) - radius_mm)
        });
        // The station can be inside of a belt, whose size is that of its orbit.
        let heights = heights.filter(|height_mm| *height_mm > 0.0);
        let near = heights.fold(f64::INFINITY, f64::min);
        let to = std::array::from_fn(|axis| at[axis] + (way[axis] / far * radius_mm * 2.5) as i64);
        Ok(Self {
            system,
            from,
            to,
            planet: *at,
            near,
        })
    }

    /// The place after `frame` frames. The ship becomes faster in the first half of the way and
    /// slower in the second one, as in a fast flight. Near the ends it goes the same share of the
    /// distance to the station or to the planet in each frame.
    fn at(&self, frame: i64) -> InGalaxy {
        let long = |one: [i64; 3], other: [i64; 3]| {
            let part = |axis: usize| (one[axis] - other[axis]) as f64;
            (0..3).map(|axis| part(axis).powi(2)).sum::<f64>().sqrt()
        };
        let (all, end) = (long(self.from, self.planet), long(self.to, self.planet));
        let (time, half) = (frame as f64 / FRAMES as f64 * 2.0, all / 2.0);
        let left = if time < 1.0 {
            all - self.near * ((half / self.near + 1.0).powf(time) - 1.0)
        } else {
            end * (half / end).powf(2.0 - time)
        };
        let at_mm = std::array::from_fn(|axis| {
            let way = (self.from[axis] - self.planet[axis]) as f64;
            self.planet[axis] + (way * (left / all)) as i64
        });
        InGalaxy {
            spot: Some(Spot::In {
                system: self.system,
                at_mm,
            }),
            rot: DetQuat::IDENTITY,
            galaxy_ms: 0,
        }
    }
}

/// The colour of a picture at a place from 0 to 1 along both edges, between its texels.
fn texel(picture: &TextureIr, across: f32, down: f32) -> [f32; 4] {
    let (side, texels) = (picture.width as usize, &picture.mips[0]);
    let place = |share: f32| {
        let at = (share * side as f32 - 0.5).clamp(0.0, (side - 1) as f32);
        (at as usize, (at as usize + 1).min(side - 1), at.fract())
    };
    let ((x0, x1, right), (y0, y1, low)) = (place(across), place(down));
    std::array::from_fn(|part| {
        let at = |x: usize, y: usize| f32::from(texels[(y * side + x) * 4 + part]) / 255.0;
        let row = |y: usize| at(x0, y) * (1.0 - right) + at(x1, y) * right;
        row(y0) * (1.0 - low) + row(y1) * low
    })
}

/// What a player sees in the direction `way`: the box, and the bodies in front of it.
fn drawn(under: [f32; 4], way: Vec3, bodies: &[(Transform, &TextureIr)]) -> [f32; 3] {
    let mut color = [under[0], under[1], under[2]];
    for (place, picture) in bodies {
        let back = place.rotation.inverse();
        let (local, middle) = (back * way, back * place.translation);
        if local.z >= 0.0 {
            continue;
        }
        let hit = (local * (middle.z / local.z) - middle) / place.scale;
        if hit.x.abs() > 1.0 || hit.y.abs() > 1.0 {
            continue;
        }
        let over = texel(picture, hit.x * 0.5 + 0.5, 0.5 - hit.y * 0.5);
        for (part, over_part) in color.iter_mut().zip(over) {
            *part += (over_part - *part) * over[3];
        }
    }
    color
}

/// The models of the bodies with the box behind them look as the sky does that is painted as a
/// whole.
fn same_sky(universe: &UniverseCatalog, flight: &Flight) -> Result<String, String> {
    let (mut said, mut ok) = (Vec::new(), true);
    for frame in [0, FRAMES * 3 / 4, FRAMES] {
        let at = flight.at(frame);
        let whole = crate::space_view::sky(universe, Some(&at)).pictures("whole");
        let stars = Sky::stars_of(universe, flight.system).ok_or("there are no stars")?;
        let stars = stars.pictures("stars");
        let pictures: BTreeMap<String, TextureIr> =
            models("sky", universe, Some(&at)).1.into_iter().collect();
        let bodies = Bodies::as_spawned(universe, Some(&at));
        let places = bodies.places("sky");
        let mut shown: Vec<_> = (bodies.ids().keys())
            .map(|slot| {
                (
                    places[&model_name("sky", *slot)],
                    &pictures[&picture_name("sky", *slot)],
                )
            })
            .collect();
        shown.sort_by(|(one, _), (other, _)| {
            (other.translation.length()).total_cmp(&one.translation.length())
        });
        let (mut sum, mut wrong) = (0.0, 0);
        for (side, face) in asset_ja::sky::faces().into_iter().enumerate() {
            let [facing, right, top] = face.map(Vec3::from_array);
            for look in 0..LOOKS * LOOKS {
                let share = |step: usize| (step as f32 + 0.5) / LOOKS as f32;
                let (across, down) = (share(look % LOOKS), share(look / LOOKS));
                let way = facing + right * (across * 2.0 - 1.0) - top * (down * 2.0 - 1.0);
                let is = drawn(texel(&stars[side].1, across, down), way.normalize(), &shown);
                let should = texel(&whole[side].1, across, down);
                let off = (0..3).map(|part| (is[part] - should[part]).abs());
                let off = off.fold(0.0, f32::max);
                sum += off;
                wrong += usize::from(off > 0.12);
            }
        }
        let count = (6 * LOOKS * LOOKS) as f32;
        let (mean, wrong) = (sum / count * 255.0, wrong as f32 / count * 100.0);
        ok &= mean < 1.5 && wrong < 0.3;
        said.push(format!(
            "after {frame} frames {} bodies, {mean:.2} of 255 off, {wrong:.2}% clearly",
            shown.len()
        ));
    }
    check(ok, said.join("; "))
}

/// A body never jumps in a flight, and few pictures are painted.
fn smooth(universe: &UniverseCatalog, flight: &Flight) -> Result<String, String> {
    let mut bodies = Bodies::as_spawned(universe, Some(&flight.at(0)));
    let (mut painted, mut most, mut before) = (0, 0.0_f32, bodies.places("sky"));
    let (mut largest, mut jump) = (0.0_f32, 0.0_f32);
    let mut steps: BTreeMap<String, f32> = BTreeMap::new();
    for frame in 1..=FRAMES {
        let now = seen(universe, &flight.at(frame));
        bodies.follow(&now, true, 1.0 / 60.0);
        // Painting itself takes longer than a frame.
        if frame % 6 == 0
            && let Some(order) = bodies.order(&now)
        {
            let picture = Picture {
                slot: order.slot,
                next: order.next,
                image: Body::nothing(),
            };
            bodies.take("sky", picture);
            painted += 1;
        }
        let places = bodies.places("sky");
        for (name, place) in &places {
            let half = |place: &Transform| place.scale.x / place.translation.length();
            largest = largest.max(half(place));
            if let Some(had) = before.get(name) {
                // How far the middle and the edge go, as angles. A body that moves smoothly goes
                // almost as far as in the frame before.
                let turned = had.translation.angle_between(place.translation);
                let step = turned + (half(place) - half(had)).abs();
                let last = steps.insert(name.clone(), step).unwrap_or(step);
                (most, jump) = (most.max(step), jump.max((step - last).abs()));
            }
        }
        before = places;
    }
    check(
        jump < 0.02 && most < 0.2 && painted < 160 && largest > 0.3,
        format!(
            "{painted} pictures in {FRAMES} frames, a body goes at most {most:.3} rad in a frame \
             and {jump:.3} rad more or less than in the frame before, the largest is \
             {largest:.2} wide"
        ),
    )
}

/// What is around a body in its picture stays free, so no square is in front of the stars.
fn see_through(universe: &UniverseCatalog, flight: &Flight) -> Result<String, String> {
    let (models, pictures) = super::models("sky", universe, Some(&flight.at(0)));
    let surface = |(model, (_, picture)): (&ModelIr, &(String, TextureIr))| {
        let hint = (model.meshes[0].transparency_hint, false);
        let facts = &picture.facts;
        crate::surface::surface(hint, 1.0, (Some(facts), &[facts]))
    };
    let blended = (models.iter().zip(&pictures)).map(surface);
    let blended = blended.filter(|surface| *surface == Surface::Blend).count();
    check(
        blended == models.len(),
        format!("{blended} of {} pictures are blended", models.len()),
    )
}

/// The checks. `station` is where the flight begins.
pub fn probes(universe: &UniverseCatalog, station: InternId) -> Checks {
    let of = |probe: fn(&UniverseCatalog, &Flight) -> Result<String, String>| {
        probe(universe, &Flight::new(universe, station)?)
    };
    vec![
        (
            "the stars are seen around a planet and not a square",
            of(see_through),
        ),
        (
            "the bodies in the sky look as in a painted sky",
            of(same_sky),
        ),
        ("the bodies in the sky move smoothly", of(smooth)),
    ]
}
