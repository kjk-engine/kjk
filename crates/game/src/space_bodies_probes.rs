//! Checks of the bodies in the sky of open space.
//!
//! No check draws a picture. They compare where [`Bodies`] has each body with the sky that
//! `space_sky` paints as a whole for the same place.

use asset_odyssey::texture::TextureIr;
use sim::DetQuat;
use sim::probe::{Checks, check};
use space_api::PlaceKind;

use super::*;

/// How many directions along each edge of a side of the sky are compared.
const LOOKS: usize = 160;

/// How many frames a flight has here.
const FRAMES: i64 = 1_200;

/// The star system of the station `station`, and a flight in it. The flight goes from the station
/// to near the planet that is the nearest one.
struct Flight {
    station: InternId,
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
            station,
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

/// A direction of a sky, by the side, the row and the column.
struct Seen {
    way: Vec3,
    /// How much the painted sky with the bodies differs there from the stars alone.
    off: f32,
}

/// The colour of a picture at a place from 0 to 1 along both edges.
fn texel(picture: &TextureIr, across: f32, down: f32) -> Vec3 {
    let (side, texels) = (picture.width as usize, &picture.mips[0]);
    let place = |share: f32| ((share * side as f32) as usize).min(side - 1);
    let first = (place(down) * side + place(across)) * 4;
    Vec3::from_array(std::array::from_fn(|part| {
        f32::from(texels[first + part]) / 255.0
    }))
}

/// What the bodies change in a sky that is painted as a whole for `at`.
fn painted(universe: &UniverseCatalog, at: &InGalaxy) -> Vec<Seen> {
    let whole = crate::space_view::sky(universe, Some(at)).pictures("whole");
    let stars = crate::space_view::stars(universe, Some(at)).pictures("stars");
    let mut seen = Vec::new();
    for (side, face) in asset_ja::sky::faces().into_iter().enumerate() {
        let [facing, right, top] = face.map(Vec3::from_array);
        for look in 0..LOOKS * LOOKS {
            let share = |step: usize| (step as f32 + 0.5) / LOOKS as f32;
            let (across, down) = (share(look % LOOKS), share(look / LOOKS));
            let way = facing + right * (across * 2.0 - 1.0) - top * (down * 2.0 - 1.0);
            let [is, was] = [&whole, &stars].map(|sky| texel(&sky[side].1, across, down));
            seen.push(Seen {
                way: way.normalize(),
                off: (is - was).abs().max_element(),
            });
        }
    }
    seen
}

/// Whether the rocks of a belt are seen near the direction `way`.
fn is_rock(rocks: &[(Vec3, f32)], way: Vec3) -> bool {
    // A texel of the painted sky is this wide at most.
    let texel = 2.0 / LOOKS as f32;
    let hits = |(rock, wide): &(Vec3, f32)| rock.dot(way) > (wide + texel).cos();
    rocks.iter().any(hits)
}

/// The bodies after a flight up to the frame `last`, and the place there.
fn flown(universe: &UniverseCatalog, flight: &Flight, last: i64) -> (Vec<Shown>, InGalaxy) {
    let mut bodies = Bodies::default();
    for frame in 0..=last {
        bodies.follow(seen(universe, &flight.at(frame)), true, 1.0 / 60.0);
    }
    // The ship stays there for a second, and the bodies come to rest.
    let at = flight.at(last);
    for _ in 0..60 {
        bodies.follow(seen(universe, &at), true, 1.0 / 60.0);
    }
    (bodies.shown(Quat::IDENTITY), at)
}

/// The square of a body has everything in it that a painted sky shows of the body.
fn squares(universe: &UniverseCatalog, flight: &Flight) -> Result<String, String> {
    let (mut said, mut ok) = (Vec::new(), true);
    for last in [0, FRAMES] {
        let (shown, at) = flown(universe, flight, last);
        let mut rocks = Vec::new();
        for body in &shown {
            if let Look::Belt(belt) = &body.look {
                rocks.extend(belt.points().into_iter().map(|rock| (rock.way, rock.wide)));
            }
        }
        // A body is in the square with half this width at the distance 1, or all around.
        let is_covered = |way: Vec3| {
            let inside = |body: &Shown| {
                let ((middle, _), Some(half)) = (body.look.place(), body.look.half()) else {
                    return !matches!(body.look, Look::Belt(_));
                };
                let along = way.dot(middle);
                // The largest circle in the square, however the square is turned.
                along > 0.0 && (way / along - middle).length() <= half + 1.0 / LOOKS as f32
            };
            shown.iter().any(inside)
        };
        let lit = painted(universe, &at)
            .into_iter()
            .filter(|one| one.off > 0.06);
        let (mut inside, mut outside) = (0, 0);
        for one in lit {
            match is_covered(one.way) || is_rock(&rocks, one.way) {
                true => inside += 1,
                false => outside += 1,
            }
        }
        ok &= outside == 0 && inside > 20;
        said.push(format!(
            "after {last} frames the painted sky shows bodies in {inside} directions with a \
             square and in {outside} without one"
        ));
    }
    check(ok, said.join("; "))
}

/// The day side of each planet is where the painted sky has it.
fn same_sky(universe: &UniverseCatalog, flight: &Flight) -> Result<String, String> {
    let (mut said, mut ok) = (Vec::new(), true);
    for last in [0, FRAMES * 3 / 4, FRAMES] {
        let (shown, at) = flown(universe, flight, last);
        let (mut day, mut dark) = (0, 0);
        for one in painted(universe, &at) {
            // The nearest planet in this direction comes first.
            let ball = shown.iter().find_map(|body| match &body.look {
                Look::Ball(ball) => {
                    let along = one.way.dot(ball.way) * ball.away;
                    let near = ball.away * ball.away - along * along;
                    // The edge of the picture is left out, because its texels are wide.
                    let hits = along > 0.0 && near < 0.85;
                    hits.then(|| {
                        let ground = one.way * (along - (1.0 - near).sqrt());
                        (ground - ball.way * ball.away).dot(ball.to_sun)
                    })
                }
                _ => None,
            });
            if ball.is_some_and(|sun| sun > 0.3) {
                day += 1;
                dark += usize::from(one.off < 0.03);
            }
        }
        // A star of the galaxy can have the colour of the ground in front of it.
        ok &= dark * 100 <= day;
        said.push(format!(
            "after {last} frames {day} directions meet the day side of a planet, and the painted \
             sky has nothing in {dark} of them"
        ));
        if last == FRAMES {
            ok &= day > 500;
        }
    }
    check(ok, said.join("; "))
}

/// A planet or a moon never jumps in a flight, also not when a point of light becomes a ball.
fn smooth(universe: &UniverseCatalog, flight: &Flight) -> Result<String, String> {
    let mut bodies = Bodies::default();
    let (mut most, mut largest, mut jump) = (0.0_f32, 0.0_f32, 0.0_f32);
    let mut before: BTreeMap<InternId, (Vec3, f32)> = BTreeMap::new();
    let mut steps: BTreeMap<InternId, f32> = BTreeMap::new();
    for frame in 0..=FRAMES {
        bodies.follow(seen(universe, &flight.at(frame)), true, 1.0 / 60.0);
        for Shown { id, look } in bodies.shown(Quat::IDENTITY) {
            let now = match look {
                Look::Ball(ball) => (ball.way, 1.0 / ball.away),
                Look::Point(point) => (point.way, 0.0),
                _ => continue,
            };
            largest = largest.max(now.1);
            let Some(had) = before.insert(id, now) else {
                continue;
            };
            // How far the middle and the edge go, as angles. A body that moves smoothly goes
            // almost as far as in the frame before.
            let step = had.0.angle_between(now.0) + (now.1 - had.1).abs();
            let last = steps.insert(id, step).unwrap_or(step);
            (most, jump) = (most.max(step), jump.max((step - last).abs()));
        }
    }
    check(
        jump < 0.02 && most < 0.2 && largest > 0.3,
        format!(
            "in {FRAMES} frames a planet goes at most {most:.3} rad in a frame and {jump:.3} rad \
             more or less than in the frame before, and the largest is {largest:.2} wide"
        ),
    )
}

/// Nobody sees a station as a point of light from inside of it. A little farther away it is one,
/// and it has a direction.
fn no_station_around(universe: &UniverseCatalog, flight: &Flight) -> Result<String, String> {
    let reach_m = f64::from(
        universe
            .station(flight.station)
            .ok_or("no station")?
            .reach_m,
    );
    let way_at = |away_m: f64| {
        let mut at = flight.at(0);
        if let Some(Spot::In { at_mm, .. }) = &mut at.spot {
            at_mm[0] += (away_m * 1e3) as i64;
        }
        let mut bodies = seen(universe, &at).into_iter();
        let station = bodies.find(|body| body.id == flight.station)?;
        Some(station.look.place().0)
    };
    let inside = [0.0, reach_m * 0.5].map(way_at);
    let outside = way_at(reach_m * 2.0);
    check(
        inside == [None; 2] && outside.is_some_and(Vec3::is_normalized),
        format!(
            "the station reaches {reach_m:.0} m. The way to it is {inside:?} from inside of it, \
             and {outside:?} from twice as far away"
        ),
    )
}

/// The checks. `station` is where the flight begins.
pub fn probes(universe: &UniverseCatalog, station: InternId) -> Checks {
    let of = |probe: fn(&UniverseCatalog, &Flight) -> Result<String, String>| {
        probe(universe, &Flight::new(universe, station)?)
    };
    vec![
        ("each body in the sky is inside of its square", of(squares)),
        (
            "the bodies in the sky are where a painted sky has them",
            of(same_sky),
        ),
        ("the bodies in the sky move smoothly", of(smooth)),
        (
            "a station is no point of light around the viewer",
            of(no_station_around),
        ),
    ]
}
