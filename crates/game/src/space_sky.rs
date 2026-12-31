//! The sky of a star system, painted from its records.
//!
//! [`Sky::seen_from`] looks up where the stars, the planets and the moons of a
//! system are at a moment of the galaxy's time, and how large each of them is
//! seen from a place. [`Sky::model`] paints them on the six sides of a box around
//! the camera (`asset_ja::sky`), with the stars of the galaxy and its clouds of
//! gas behind them. No file of a game is used.
//!
//! The picture is that of one moment. In open space the suns, the planets, the moons
//! and the belts are drawn on the graphics card in each frame (`space_bodies`, and the
//! crate `game_space`). [`Body::all`] says where they are, and [`Sky::stars_of`] paints
//! the rest.
//!
//! Somebody who stands on a planet has the ground and the air around ([`Around`]). The air is
//! bright by day, so the stars are not seen then, and it is red where the star rises and sets.

use asset_odyssey::model::ModelIr;
use asset_odyssey::texture::{Encoding, TextureFacts, TextureIr};
use bevy::math::{DQuat, DVec3, Quat, Vec3};
use sim::InternId;
use space_api::records::{BodyKind, BodyRecord, LookRecord};
use space_api::{BodyDef, PlaceKind, UniverseCatalog};

/// The sides of the sky's pictures, in texels.
const SKY_SIDE: u32 = 1_024;

/// The sides of the pictures of the clouds of gas, which have no sharp edges.
const HAZE_SIDE: usize = 128;

/// A body that is seen smaller than this is a point of light. The number is the
/// sine of half the angle.
const POINT: f32 = 0.0014;

/// How much of its light the dark side of a planet has.
const NIGHT: f32 = 0.015;

/// How much thicker than in the record the air of a planet is drawn. A thin line
/// would be less than a texel wide.
pub const AIR_SHOWN: f32 = 2.2;

/// How far from the middle of the area its star is put, in metres. The way to it
/// turns by less than half a degree over the longest flight.
const SUN_AWAY: f32 = 2.0e7;

/// How strongly the star lights a side that faces it.
const SUN_LIGHT: f32 = 1.15;

/// How much of the star's own colour its light has. The rest is white.
const SUN_TINT: f32 = 0.6;

/// A planet with a larger radius than this has bands of clouds, as Jupiter has.
const GIANT_KM: f64 = 20_000.0;

/// How far the light of a star is seen around it, in the widths of the star.
const GLOW_REACH: f32 = 40.0;

/// How wide the square of a star with its glow can be, as the tangent of half its angle.
const WIDEST: f32 = 2.5;

/// A body that reaches over more of the sky than this is all around the viewer. The number is
/// the sine of half the angle.
const AROUND: f32 = 0.9;

/// How wide the square of a body is that is seen as a point, as the tangent of half its angle.
const POINT_WIDE: f32 = 0.0018;

/// The width of a belt or a ring whose record says none, as a share of its radius.
const ROCKS_WIDE: f64 = 0.4;

/// How many rocks of a belt are drawn.
const ROCKS: usize = 3_600;

/// How thick a belt is, as a share of its radius.
const ROCKS_THICK: f32 = 0.018;

/// The smallest and the largest rock of a belt, in radii of the belt. Each one stands for many.
const ROCK_SIZES: [f32; 2] = [2.0e-5, 6.0e-4];

/// No rock is seen smaller than this. The number is the sine of half the angle.
const LEAST_ROCK: f32 = 0.0013;

/// How bright the rocks of a belt are. Without this, nobody would see them beside the stars.
const ROCK_LIGHT: f32 = 5.0;

/// A station that is seen smaller than this becomes darker with its distance. The number is the
/// sine of half the angle.
const BRIGHT_STATION: f32 = 0.0015;

/// A station with less light than this is not seen.
const LEAST_LIGHT: f32 = 0.03;

/// How long the clouds of a planet take to drift around it once, in milliseconds.
const CLOUDS_MS: u64 = 9 * 24 * 3_600_000;

/// The colour of the air and of the star's light when the star is at the horizon.
const DUSK: Vec3 = Vec3::new(1.0, 0.52, 0.26);

/// How dark the ground is at night, as a share of its colour by day.
const NIGHT_GROUND: f32 = 0.04;

/// The sky goes over into the ground between these heights above and below the horizon. The
/// number is the sine of the angle.
const HORIZON: f32 = 0.003;

/// Something bright that lights the bodies.
#[derive(Clone)]
pub struct Sun {
    pub way: Vec3,
    /// The sine of half the angle that it is seen at.
    pub wide: f32,
    pub color: Vec3,
    pub light: f32,
}

/// A planet or a moon, seen from the place of the viewer.
#[derive(Clone)]
pub struct Ball {
    pub way: Vec3,
    /// How far its middle is, in its own radii.
    pub away: f32,
    /// The direction from it to the star that lights it.
    pub to_sun: Vec3,
    /// How it has turned around itself.
    pub turned: DQuat,
    /// How far its clouds have drifted over the ground, in radians.
    pub clouds: f32,
    pub seed: u32,
    pub color: Vec3,
    pub second_color: Vec3,
    pub air_color: Vec3,
    /// How high the air is, in radii.
    pub air: f32,
    pub giant: bool,
    pub ring: Option<Ring>,
}

/// The rocks around a planet.
#[derive(Clone, Copy)]
pub struct Ring {
    /// The way out of its plane.
    pub axis: Vec3,
    /// Its edges, in radii of the planet.
    pub inner: f32,
    pub outer: f32,
    pub color: Vec3,
}

/// The rocks around a star.
#[derive(Clone)]
pub struct Belt {
    /// The way to its middle, and how far that is in radii of the belt.
    pub way: Vec3,
    pub away: f32,
    pub turned: DQuat,
    /// How wide it is, in its radii.
    pub wide: f32,
    pub color: Vec3,
    pub seed: u32,
}

/// A rock of a belt.
pub struct Rock {
    /// Its place along the axes of the belt, in radii of the belt.
    pub at: Vec3,
    pub size: f32,
    /// How bright it is and how warm its colour is, from 0 to 1.
    pub bright: f32,
    pub warm: f32,
}

/// A star of the galaxy or something in a star system that is far away.
#[derive(Clone)]
pub struct Point {
    pub way: Vec3,
    /// How wide it is, as the tangent of half its angle.
    pub wide: f32,
    pub light: Vec3,
}

/// Something in a star system, seen from a place there.
#[derive(Clone)]
pub struct Body {
    pub id: InternId,
    /// How far away it is, in millimetres.
    pub distance: f64,
    pub look: Look,
}

#[derive(Clone)]
pub enum Look {
    Sun(Sun),
    Ball(Box<Ball>),
    Belt(Belt),
    /// A planet or a moon that is only a point of light.
    Point(Point),
    /// A station whose vehicle has the record `vehicle`. It is a point of light too, until its
    /// ship is drawn.
    Station {
        vehicle: InternId,
        point: Point,
    },
}

/// The ground and the air around somebody who stands on a planet or a moon. Up is the Z axis.
#[derive(Clone, Copy)]
pub struct Around {
    /// The direction to the star that lights the planet most.
    pub sun: Vec3,
    /// The colour of the air. Without air the sky is black by day too.
    pub air: Option<Vec3>,
    ground: Vec3,
}

/// What a place in a star system has around it.
pub struct Sky {
    suns: Vec<Sun>,
    /// The nearest one comes last.
    balls: Vec<Ball>,
    points: Vec<Point>,
    haze: Vec3,
    seed: u32,
    around: Option<Around>,
}

impl Sky {
    /// The same sky for a viewer who leans against the plane in which the planets
    /// go round, as a station can.
    pub fn leaning(mut self, lean: Quat) -> Self {
        for sun in &mut self.suns {
            sun.way = lean * sun.way;
        }
        for ball in &mut self.balls {
            ball.way = lean * ball.way;
            ball.to_sun = lean * ball.to_sun;
            ball.turned = lean.as_dquat() * ball.turned;
            if let Some(ring) = &mut ball.ring {
                ring.axis = lean * ring.axis;
            }
        }
        for point in &mut self.points {
            point.way = lean * point.way;
        }
        self
    }

    /// The same sky for somebody who stands on a planet or a moon that looks like `look`. The Z
    /// axis is up for a viewer who leans as this one does. There is no day without a star.
    pub fn standing_on(mut self, look: &LookRecord) -> Self {
        let [one, other] = [look.color, look.second_color].map(Vec3::from_array);
        self.around = self.brightest().map(|sun| Around {
            sun: sun.way,
            air: (look.air_km > 0.0).then(|| Vec3::from_array(look.air_color)),
            ground: one.midpoint(other) * 0.6,
        });
        self
    }

    /// What is around somebody who stands on a planet. There is none in space.
    pub fn around(&self) -> Option<&Around> {
        self.around.as_ref()
    }

    fn brightest(&self) -> Option<&Sun> {
        brightest(self.suns.iter())
    }

    /// The star that lights this place most, as the sun of a scene.
    pub fn sun(&self) -> Option<level_data::area::Sun> {
        Some(self.brightest()?.of_scene())
    }

    /// The sky at the body or the station `place` at `galaxy_ms`.
    pub fn seen_from(catalog: &UniverseCatalog, place: InternId, galaxy_ms: u64) -> Option<Self> {
        let here = catalog.place_mm(place, galaxy_ms)?;
        Self::at(catalog, catalog.place(place)?.system, here, galaxy_ms)
    }

    /// The sky far from every star. Only the stars of the galaxy are seen there.
    pub fn between_the_stars() -> Self {
        let look = LookRecord::default();
        Self {
            suns: Vec::new(),
            balls: Vec::new(),
            points: galaxy(look.stars, 0),
            haze: Vec3::ZERO,
            seed: 0,
            around: None,
        }
    }

    /// The sky at `here` in the star system `system` at `galaxy_ms`. The place is in
    /// millimetres from the middle of the system. A body that the viewer is inside of is left
    /// out. There is no sky for a system that no record describes.
    pub fn at(
        catalog: &UniverseCatalog,
        system: InternId,
        here: [i64; 3],
        galaxy_ms: u64,
    ) -> Option<Self> {
        let bodies = Body::all(catalog, system, here, galaxy_ms)?;
        let mut sky = Self::stars_of(catalog, system)?;
        let mut balls = Vec::new();
        for body in bodies {
            match body.look {
                Look::Sun(sun) => sky.suns.push(sun),
                Look::Ball(ball) => balls.push((body.distance, *ball)),
                Look::Belt(belt) => sky.points.extend(belt.points()),
                Look::Point(point) | Look::Station { point, .. } => sky.points.push(point),
            }
        }
        balls.sort_by(|(one, _), (other, _)| other.total_cmp(one));
        sky.balls = balls.into_iter().map(|(_, ball)| ball).collect();
        Some(sky)
    }

    /// The stars and the clouds of gas that are seen in the star system `system`, without its
    /// own bodies.
    pub fn stars_of(catalog: &UniverseCatalog, system: InternId) -> Option<Self> {
        let system = catalog.system(system)?;
        let look = catalog.look(system.record.look.as_deref());
        let plain = LookRecord::default();
        let look = look.map_or(&plain, |look| &look.record);
        let seed = system.id.0 as u32;
        Some(Self {
            suns: Vec::new(),
            balls: Vec::new(),
            points: galaxy(look.stars, seed),
            haze: Vec3::from_array(look.haze_color),
            seed,
            around: None,
        })
    }

    /// The sky as a model with the name of the stage `level`, and its six
    /// pictures. The sides are `half` metres from the middle.
    pub fn model(&self, level: &str, half: f32) -> (ModelIr, Vec<(String, TextureIr)>) {
        let names = names(level);
        // Each side takes a moment, so all six are painted at once.
        let pictures = std::thread::scope(|scope| {
            let sides = asset_ja::sky::faces()
                .map(|face| scope.spawn(move || self.picture(face.map(Vec3::from_array))));
            (sides.into_iter().zip(&names))
                .filter_map(|(side, name)| Some((name.clone(), side.join().ok()?)))
                .collect()
        });
        (asset_ja::sky::model(level, names, half), pictures)
    }

    /// The six pictures of [`Self::model`] alone. They are painted one after the other, so the
    /// game that runs meanwhile keeps its other cores.
    pub fn pictures(&self, level: &str) -> Vec<(String, TextureIr)> {
        (names(level).into_iter().zip(asset_ja::sky::faces()))
            .map(|(name, face)| (name, self.picture(face.map(Vec3::from_array))))
            .collect()
    }

    /// The light from the direction `way` without the stars of the galaxy, and
    /// how much of those is seen there.
    fn light(&self, way: Vec3) -> (Vec3, f32) {
        let (mut light, mut seen) = (Vec3::ZERO, 1.0);
        for ball in self.balls.iter().rev() {
            let ring = ball.ring_at(way);
            if let Some(rocks) = ring.as_ref().filter(|rocks| rocks.in_front) {
                light += rocks.light * rocks.hides * seen;
                seen *= 1.0 - rocks.hides;
            }
            match ball.hit(way) {
                Hit::Ground(ground) => return (light + ground * seen, 0.0),
                Hit::Air(air) => light += air * seen,
                Hit::Nothing => {}
            }
            if let Some(rocks) = ring.filter(|rocks| !rocks.in_front) {
                light += rocks.light * rocks.hides * seen;
                seen *= 1.0 - rocks.hides;
            }
        }
        let suns = self.suns.iter().map(|sun| sun.light(way));
        (light + suns.sum::<Vec3>() * seen, seen)
    }

    /// What is seen in the direction `way`. The stars of the galaxy and the clouds of gas have the
    /// light `far` there.
    pub fn seen(&self, way: Vec3, far: Vec3) -> Vec3 {
        if let Some(around) = &self.around
            && way.z < -HORIZON
        {
            return around.land();
        }
        let (own, seen) = self.light(way);
        match &self.around {
            Some(around) => around.shown(way, own, far * seen),
            None => own + far * seen,
        }
    }

    /// One side of the sky. `facing` is the middle of the side, and `right` and
    /// `top` are the directions along it.
    fn picture(&self, [facing, right, top]: [Vec3; 3]) -> TextureIr {
        let side = SKY_SIDE as usize;
        let share = |texel: usize, of: usize| (texel as f32 + 0.5) / of as f32 * 2.0 - 1.0;
        let way = |across: f32, down: f32| (facing + right * across - top * down).normalize();
        let mut stars = vec![Vec3::ZERO; side * side];
        for point in &self.points {
            point.paint([facing, right, top], side, &mut stars);
        }
        let haze: Vec<f32> = (0..HAZE_SIDE * HAZE_SIDE)
            .map(|texel| {
                let (x, y) = (texel % HAZE_SIDE, texel / HAZE_SIDE);
                let way = way(share(x, HAZE_SIDE), share(y, HAZE_SIDE));
                let cloud = layered(way * 2.2, self.seed, 5);
                let thick = layered(way * 1.1 + Vec3::splat(9.0), self.seed ^ 0x5bd1, 3);
                (cloud * 1.7 - 0.55).clamp(0.0, 1.0) * (thick * 1.8 - 0.4).clamp(0.15, 1.0)
            })
            .collect();
        let mut texels = Vec::with_capacity(side * side * 4);
        for y in 0..side {
            for x in 0..side {
                let gas = self.haze * between(&haze, x, y, side);
                let far = stars[y * side + x] + gas;
                let all = self.seen(way(share(x, side), share(y, side)), far);
                // A little noise hides the steps between two dark colours.
                let noise = lattice([x as i32, y as i32, 0], self.seed) - 0.5;
                texels.extend(
                    all.to_array()
                        .map(|part| (part.clamp(0.0, 1.0) * 255.0 + noise + 0.5) as u8),
                );
                texels.push(255);
            }
        }
        texture(SKY_SIDE, texels)
    }
}

impl Around {
    /// How much of the day's light there is, from 0 at night to 1. The air is bright for a while
    /// before the star rises and after it sets.
    pub fn day(&self) -> f32 {
        match self.air {
            Some(_) => smooth(-0.12, 0.20, self.sun.z),
            None => self.direct(),
        }
    }

    /// How much of the light of the star itself reaches the ground, from 0 to 1.
    pub fn direct(&self) -> f32 {
        let [low, high] = match self.air {
            Some(_) => [-0.02, 0.12],
            None => [-0.005, 0.005],
        };
        smooth(low, high, self.sun.z)
    }

    /// How much of the colour of [`Self::low_light`] the air gives the light, from 0 to 1. It is
    /// most when the star is at the horizon.
    pub fn dusk(&self) -> f32 {
        self.air
            .map_or(0.0, |_| (-(self.sun.z / 0.14).powi(2)).exp())
    }

    /// The colour that is left of white light when it comes from the star to the ground.
    pub fn low_light(&self) -> Vec3 {
        Vec3::ONE.lerp(DUSK, self.dusk())
    }

    fn land(&self) -> Vec3 {
        self.ground * (NIGHT_GROUND + (1.0 - NIGHT_GROUND) * self.day())
    }

    /// The light from the direction `way`. The suns, the planets and the moons have the light
    /// `own` there without the air, and what is behind them has `far`.
    fn shown(&self, way: Vec3, own: Vec3, far: Vec3) -> Vec3 {
        let sky = match self.air {
            None => own + far,
            Some(color) => {
                let (day, dusk) = (self.day(), self.dusk());
                // There is more air in the line of sight near the horizon.
                let low = (1.0 - way.z.clamp(0.0, 1.0)).powi(5);
                let sunward = Vec3::new(self.sun.x, self.sun.y, 0.0).normalize_or_zero();
                let toward = (0.5 + 0.5 * way.dot(sunward)).powi(2);
                let air = color.lerp(Vec3::ONE, 0.5 * low) * (0.7 + 0.3 * low) * day;
                let air = air.lerp(DUSK, dusk * low * toward * 0.9);
                // The bright air hides the stars, and only the bodies are seen through it.
                air + own * Vec3::ONE.lerp(DUSK, dusk * low) + far * (1.0 - day).powi(3)
            }
        };
        sky.lerp(self.land(), smooth(-HORIZON, HORIZON, -way.z))
    }
}

impl Body {
    /// The bodies of the star system `system`, seen from `here` at `galaxy_ms`. They are in the
    /// order of the records. A body that the viewer is inside of is left out, and so is a station
    /// that is too far away. A ring belongs to its planet. There are none for a system that no
    /// record describes.
    pub fn all(
        catalog: &UniverseCatalog,
        system: InternId,
        here: [i64; 3],
        galaxy_ms: u64,
    ) -> Option<Vec<Self>> {
        let system = catalog.system(system)?;
        let main = InternId::of(system.record.stars.first()?);
        let light_from = catalog.place_mm(main, galaxy_ms)?;
        let mut bodies = Vec::new();
        for id in &system.places {
            let Some(place) = catalog.place(*id) else {
                continue;
            };
            let at = catalog.place_mm(*id, galaxy_ms)?;
            let to = away(here, at);
            let distance = to.length();
            let way = (to / distance.max(1.0)).as_vec3();
            if place.kind == PlaceKind::Station {
                bodies.extend(Self::station(catalog, *id, way, distance));
                continue;
            }
            let Some(body) = catalog.body(*id) else {
                continue;
            };
            let look = look_of_body(catalog, &body.record);
            let color = Vec3::from_array(look.color);
            // The radius in millimetres.
            let radius = body.record.radius_km * 1e6;
            let far = (distance / radius) as f32;
            if place.kind == PlaceKind::Body(BodyKind::Belt) {
                let look = Look::Belt(Belt {
                    way,
                    away: far,
                    turned: turned(body.turned(galaxy_ms)),
                    wide: rocks_wide(&body.record) as f32,
                    color,
                    seed: id.0 as u32,
                });
                bodies.push(Self {
                    id: *id,
                    distance,
                    look,
                });
                continue;
            }
            if distance <= radius {
                continue;
            }
            let wide = (radius / distance) as f32;
            let to_sun = away(at, light_from).normalize_or_zero().as_vec3();
            let look = match place.kind {
                PlaceKind::Body(BodyKind::Star) => Look::Sun(Sun {
                    way,
                    wide,
                    color,
                    light: look.light,
                }),
                PlaceKind::Body(BodyKind::Planet | BodyKind::Moon) if wide < POINT => {
                    // As much of it is lit as of the moon at the same angle.
                    let lit = 0.5 - 0.5 * way.dot(to_sun);
                    Look::Point(Point {
                        way,
                        wide: POINT_WIDE,
                        light: color * (0.35 + wide / POINT) * lit * 1.6,
                    })
                }
                PlaceKind::Body(BodyKind::Planet | BodyKind::Moon) => {
                    let drifted = (galaxy_ms % CLOUDS_MS) as f64 / CLOUDS_MS as f64;
                    Look::Ball(Box::new(Ball {
                        way,
                        away: far,
                        to_sun,
                        turned: turned(body.turned(galaxy_ms)),
                        clouds: (drifted * std::f64::consts::TAU) as f32,
                        seed: id.0 as u32,
                        color,
                        second_color: Vec3::from_array(look.second_color),
                        air_color: Vec3::from_array(look.air_color),
                        air: look.air_km / body.record.radius_km as f32,
                        giant: body.record.radius_km > GIANT_KM,
                        ring: ring_of(catalog, &system.places, body, galaxy_ms),
                    }))
                }
                _ => continue,
            };
            bodies.push(Self {
                id: *id,
                distance,
                look,
            });
        }
        Some(bodies)
    }

    /// The station `id`, which is `distance` millimetres away in the direction `way`. A station
    /// without a vehicle cannot be seen. Neither can one that the viewer is inside of, because a
    /// point of light needs a direction.
    fn station(catalog: &UniverseCatalog, id: InternId, way: Vec3, distance: f64) -> Option<Self> {
        let station = catalog.station(id)?;
        let vehicle = InternId::of(station.record.vehicle.as_ref()?);
        let reach = f64::from(station.reach_m) * 1e3;
        if distance <= reach.max(1.0) {
            return None;
        }
        let sine = (reach / distance) as f32;
        let light = (sine / BRIGHT_STATION).min(1.0).sqrt();
        let point = Point {
            way,
            wide: POINT_WIDE,
            light: Vec3::new(1.0, 0.96, 0.88) * light,
        };
        (light > LEAST_LIGHT).then_some(Self {
            id,
            distance,
            look: Look::Station { vehicle, point },
        })
    }
}

impl Look {
    /// The same body for a viewer who leans, as in [`Sky::leaning`].
    pub fn leaning(mut self, lean: Quat) -> Self {
        match &mut self {
            Self::Sun(sun) => sun.way = lean * sun.way,
            Self::Point(point) | Self::Station { point, .. } => point.way = lean * point.way,
            Self::Belt(belt) => {
                belt.way = lean * belt.way;
                belt.turned = lean.as_dquat() * belt.turned;
            }
            Self::Ball(ball) => {
                ball.way = lean * ball.way;
                ball.to_sun = lean * ball.to_sun;
                ball.turned = lean.as_dquat() * ball.turned;
                if let Some(ring) = &mut ball.ring {
                    ring.axis = lean * ring.axis;
                }
            }
        }
        self
    }

    /// The direction in which its middle is seen, and how far that is in its own radii. A point
    /// of light has no radius, and its distance is 1.
    pub fn place(&self) -> (Vec3, f32) {
        match self {
            Self::Sun(sun) => (sun.way, 1.0 / sun.wide),
            Self::Ball(ball) => (ball.way, ball.away),
            Self::Belt(belt) => (belt.way, belt.away),
            Self::Point(point) | Self::Station { point, .. } => (point.way, 1.0),
        }
    }

    /// Whether it is a point of light, which has no size.
    pub fn is_point(&self) -> bool {
        matches!(self, Self::Point(_) | Self::Station { .. })
    }

    /// The same body in another direction and at another distance.
    pub fn placed(mut self, way: Vec3, away: f32) -> Self {
        match &mut self {
            Self::Sun(sun) => (sun.way, sun.wide) = (way, 1.0 / away),
            Self::Ball(ball) => (ball.way, ball.away) = (way, away),
            Self::Belt(belt) => (belt.way, belt.away) = (way, away),
            Self::Point(point) | Self::Station { point, .. } => point.way = way,
        }
        self
    }

    /// Half of the width of the square that it is drawn on, as the tangent of the angle from its
    /// middle. A body that is all around the viewer has none, and neither has a belt.
    pub fn half(&self) -> Option<f32> {
        match self {
            Self::Sun(sun) => Some((sun.shown() * GLOW_REACH).min(WIDEST)),
            Self::Point(point) | Self::Station { point, .. } => Some(point.wide * 1.5),
            Self::Belt(_) => None,
            Self::Ball(ball) => {
                // The edge of the air or of the ring, and a little room around it.
                let sine = ball.reach() / ball.away;
                let half = sine / (1.0 - sine * sine).max(1e-6).sqrt() * 1.02 + 0.0005;
                (sine < AROUND).then_some(half)
            }
        }
    }
}

/// The look with the id `name`, or the plain one.
fn look_of(catalog: &UniverseCatalog, name: Option<&str>) -> LookRecord {
    (catalog.look(name)).map_or_else(LookRecord::default, |look| look.record.clone())
}

/// The colours of a planet or a moon whose record names no look. It is grey rock with darker
/// plains, about as bright as the moons that everybody knows. White ground in the full light of a
/// star is too bright for a picture.
const ROCK: [f32; 3] = [0.46, 0.43, 0.40];
const PLAINS: [f32; 3] = [0.30, 0.29, 0.29];

/// The look of the body with the record `body`.
pub(crate) fn look_of_body(catalog: &UniverseCatalog, body: &BodyRecord) -> LookRecord {
    let look = look_of(catalog, body.look.as_deref());
    match body.kind {
        BodyKind::Planet | BodyKind::Moon if body.look.is_none() => LookRecord {
            color: ROCK,
            second_color: PLAINS,
            ..look
        },
        _ => look,
    }
}

/// How wide the belt or the ring `rocks` is, as a share of its radius.
fn rocks_wide(rocks: &BodyRecord) -> f64 {
    match rocks.width_km {
        0.0 => ROCKS_WIDE,
        width_km => (width_km / rocks.radius_km).min(1.9),
    }
}

/// The first ring around `planet` among the places `places` of its system.
fn ring_of(
    catalog: &UniverseCatalog,
    places: &[InternId],
    planet: &BodyDef,
    galaxy_ms: u64,
) -> Option<Ring> {
    let is_own = |id: &&InternId| {
        catalog.place(**id).is_some_and(|place| {
            place.kind == PlaceKind::Body(BodyKind::Ring) && place.parent == Some(planet.id)
        })
    };
    let ring = catalog.body(*places.iter().find(is_own)?)?;
    let middle = ring.record.radius_km / planet.record.radius_km;
    let half = middle * rocks_wide(&ring.record) / 2.0;
    // A ring that does not turn by itself is over the equator of its planet.
    let turns = if ring.record.spin.is_some() {
        ring
    } else {
        planet
    };
    let color = look_of(catalog, ring.record.look.as_deref()).color;
    Some(Ring {
        axis: (turned(turns.turned(galaxy_ms)) * DVec3::Z).as_vec3(),
        // No rock is inside of the planet.
        inner: (middle - half).max(1.02) as f32,
        outer: (middle + half) as f32,
        color: Vec3::from_array(color),
    })
}

/// A square picture with `side` texels along each edge.
fn texture(side: u32, texels: Vec<u8>) -> TextureIr {
    TextureIr {
        width: side,
        height: side,
        encoding: Encoding::Rgba8,
        mips: vec![texels],
        cube: false,
        frames: 1,
        facts: TextureFacts {
            clamp: true,
            ..TextureFacts::default()
        },
        faces: Vec::new(),
        frame_mips: Vec::new(),
    }
}

/// The names of the pictures of the sky of `level`.
fn names(level: &str) -> [String; 6] {
    asset_ja::sky::SIDES.map(|side| format!("kjk_{level}_{side}"))
}

/// The way from one place of a system to another one, in millimetres. The places
/// are subtracted as whole numbers, so nothing is lost far from the star.
fn away(from: [i64; 3], to: [i64; 3]) -> DVec3 {
    DVec3::from_array(std::array::from_fn(|axis| (to[axis] - from[axis]) as f64))
}

/// The rotation `rotation` of a body.
pub fn turned(rotation: sim::DetQuat) -> DQuat {
    let [x, y, z, w] = rotation.unit();
    DQuat::from_xyzw(x, y, z, w)
}

/// The star of `suns` that lights a place most.
fn brightest<'a>(suns: impl Iterator<Item = &'a Sun>) -> Option<&'a Sun> {
    let bright = |sun: &Sun| sun.light * sun.wide * sun.wide;
    suns.max_by(|a, b| bright(a).total_cmp(&bright(b)))
}

/// The star of `bodies` that lights the place most, as the sun of a scene.
pub fn sun_of(bodies: &[Body]) -> Option<level_data::area::Sun> {
    let suns = bodies.iter().filter_map(|body| match &body.look {
        Look::Sun(sun) => Some(sun),
        _ => None,
    });
    Some(brightest(suns)?.of_scene())
}

impl Sun {
    /// The star as the sun of a scene. It is far outside of any area, so its light comes from the
    /// same side everywhere.
    fn of_scene(&self) -> level_data::area::Sun {
        level_data::area::Sun {
            at: (self.way * SUN_AWAY).to_array(),
            colour: Vec3::ONE.lerp(self.color, SUN_TINT).to_array(),
            multiplier: SUN_LIGHT,
            radius: SUN_AWAY * 100.0,
        }
    }

    /// The sine of half the angle that its light comes from. A star that is seen small glows as
    /// far as a larger one.
    pub fn shown(&self) -> f32 {
        self.wide.max(0.009)
    }

    fn light(&self, way: Vec3) -> Vec3 {
        let along = way.dot(self.way);
        if along <= 0.0 {
            return Vec3::ZERO;
        }
        // The distance from the middle in the widths of the star.
        let wide = self.shown();
        let far = (way / along - self.way).length();
        let glow = 1.0 / (1.0 + (far / wide).powi(2) * 0.35);
        let wash = (-far / wide * 0.10).exp() * 0.12;
        let disc = if far < self.wide.max(0.006) { 2.2 } else { 0.0 };
        self.color * (glow + wash + disc) * self.light.max(0.4)
    }
}

/// What a look at a planet meets.
enum Hit {
    Ground(Vec3),
    Air(Vec3),
    Nothing,
}

/// What a look at the ring of a planet meets.
struct Rocks {
    light: Vec3,
    /// How much of what is behind them they hide, from 0 to 1.
    hides: f32,
    /// Whether they are nearer than the planet.
    in_front: bool,
}

impl Ball {
    /// How far from its middle its air or its ring goes, in radii.
    pub fn reach(&self) -> f32 {
        let ring = self.ring.map_or(0.0, |ring| ring.outer);
        ring.max(1.0 + self.air * AIR_SHOWN)
    }

    fn ring_at(&self, way: Vec3) -> Option<Rocks> {
        let ring = self.ring?;
        let middle = self.way * self.away;
        let along = middle.dot(ring.axis) / way.dot(ring.axis);
        // This is wrong for a line of sight along the plane too.
        if !(along > 0.0 && along.is_finite()) {
            return None;
        }
        let at = way * along - middle;
        let share = (at.length() - ring.inner) / (ring.outer - ring.inner);
        if !(0.0..=1.0).contains(&share) {
            return None;
        }
        let bands = layered(Vec3::new(share * 24.0, 0.5, 0.5), self.seed ^ 0x52, 3) - 0.5;
        let edges = smooth(0.0, 0.06, share) * (1.0 - smooth(0.92, 1.0, share));
        let behind = at.dot(self.to_sun);
        let is_dark = behind < 0.0 && (at - self.to_sun * behind).length() < 1.0;
        let slant = ring.axis.dot(self.to_sun).abs().sqrt();
        Some(Rocks {
            light: ring.color * if is_dark { NIGHT } else { 0.45 + 0.55 * slant },
            hides: (0.6 + bands * 1.6).clamp(0.0, 0.95) * edges,
            in_front: along < middle.dot(way),
        })
    }

    fn hit(&self, way: Vec3) -> Hit {
        let along = way.dot(self.way) * self.away;
        if along <= 0.0 {
            return Hit::Nothing;
        }
        // The square of how near the line of sight comes to the middle, in radii.
        let near = self.away * self.away - along * along;
        let air = self.air * AIR_SHOWN;
        if near >= 1.0 {
            let height = near.sqrt() - 1.0;
            if air <= 0.0 || height >= air {
                return Hit::Nothing;
            }
            let side = (way * along - self.way * self.away).normalize_or_zero();
            let day = (side.dot(self.to_sun) * 1.1 + 0.25).clamp(0.0, 1.0);
            let thin = (1.0 - height / air).powi(2);
            return Hit::Air(self.air_color * thin * day * 0.8);
        }
        let ground = way * (along - (1.0 - near).sqrt()) - self.way * self.away;
        let sun = ground.dot(self.to_sun);
        let day = (sun * 1.1 + 0.05).clamp(NIGHT, 1.0);
        let mut light = self.surface(ground) * day;
        if air > 0.0 {
            // There is more air in the line of sight near the edge.
            let edge = 1.0 - (1.0 - near).sqrt();
            let day = (sun * 1.2 + 0.20).clamp(0.0, 1.0);
            let much = (0.10 + edge * edge * 0.75) * day;
            light = light.lerp(self.air_color, much.clamp(0.0, 0.85) * day.sqrt());
        }
        Hit::Ground(light)
    }

    /// The colour of the ground in the direction `ground` from the middle.
    fn surface(&self, ground: Vec3) -> Vec3 {
        let own = (self.turned.inverse() * ground.as_dvec3()).as_vec3();
        self.land(own)
            .lerp(Vec3::splat(0.92), self.cloud_cover(own))
    }

    /// How much the clouds over the ground at `own` hide of it, from 0 to 1. The direction is
    /// along the axes of the planet.
    pub fn cloud_cover(&self, own: Vec3) -> f32 {
        if self.air <= 0.0 || self.giant {
            return 0.0;
        }
        let clouds = layered(own * 3.6 + Vec3::splat(20.0), self.seed ^ 0x99, 5);
        smooth(0.54, 0.74, clouds) * 0.85
    }

    /// The colour of the ground at `own` without clouds. The direction is along the axes of the
    /// planet.
    pub fn land(&self, own: Vec3) -> Vec3 {
        if self.giant {
            let bent = own.z + (layered(own * 3.0, self.seed, 3) - 0.5) * 0.12;
            let bands = layered(Vec3::new(0.5, 0.5, bent * 7.0), self.seed ^ 0x77, 3);
            return self
                .color
                .lerp(self.second_color, smooth(0.25, 0.75, bands));
        }
        let land = layered(own * 2.4, self.seed, 5);
        let rough = 0.78 + 0.44 * layered(own * 9.0, self.seed ^ 0x31, 3);
        self.color.lerp(self.second_color, smooth(0.46, 0.56, land)) * rough
    }
}

impl Belt {
    /// Its rocks. Every game makes the same ones.
    pub fn rocks(&self) -> Vec<Rock> {
        let mut dice = Dice(self.seed, 0);
        let [small, large] = ROCK_SIZES;
        (0..ROCKS)
            .map(|_| {
                let (sin, cos) = (dice.next() * std::f32::consts::TAU).sin_cos();
                // More of them are in the middle of the belt than at its edges.
                let far = 1.0 + (dice.next() + dice.next() - 1.0) * self.wide / 2.0;
                let high = (dice.next() + dice.next() + dice.next() - 1.5) * ROCKS_THICK;
                Rock {
                    at: Vec3::new(cos * far, sin * far, high),
                    size: small + (large - small) * dice.next().powi(10),
                    bright: 0.3 + 0.7 * dice.next().powi(3),
                    warm: dice.next(),
                }
            })
            .collect()
    }

    /// The rocks as points of light, for a sky that is painted.
    pub fn points(&self) -> Vec<Point> {
        let (middle, turned) = (self.way * self.away, self.turned.as_quat());
        let point = |rock: Rock| {
            let from_middle = turned * rock.at;
            let to = middle + from_middle;
            let far = to.length().max(1e-6);
            let (way, sine) = (to / far, rock.size / far);
            let lit = 0.675 + 0.325 * way.dot(from_middle.normalize());
            let small = (sine / LEAST_ROCK).min(1.0).powf(0.35) * ROCK_LIGHT;
            Point {
                way,
                wide: sine.max(LEAST_ROCK),
                light: self.color * (0.8 + 0.4 * rock.warm) * small * lit * rock.bright,
            }
        };
        self.rocks().into_iter().map(point).collect()
    }
}

impl Point {
    /// Adds the point to a side of the sky with `side` texels along each edge.
    fn paint(&self, [facing, right, top]: [Vec3; 3], side: usize, light: &mut [Vec3]) {
        let along = self.way.dot(facing);
        if along < 0.5 {
            return;
        }
        let at = self.way / along;
        let (across, down) = (at.dot(right), -at.dot(top));
        let texel = |place: f32| (place + 1.0) / 2.0 * side as f32;
        let share = |texel: usize| (texel as f32 + 0.5) / side as f32 * 2.0 - 1.0;
        let reach = self.wide * side as f32;
        let span = |middle: f32| {
            let low = (texel(middle) - reach).floor().max(0.0) as usize;
            let high = (texel(middle) + reach).ceil().clamp(0.0, side as f32) as usize;
            low..high
        };
        for y in span(down) {
            for x in span(across) {
                let far = (share(x) - across).hypot(share(y) - down) / self.wide;
                light[y * side + x] += self.light * (1.0 - far).max(0.0).powi(2);
            }
        }
    }
}

/// Numbers from 0 to 1 in no order that a player would see. The same seed always
/// gives the same ones.
struct Dice(u32, i32);

impl Dice {
    fn next(&mut self) -> f32 {
        self.1 += 1;
        lattice([self.1, 0x6b, 0x6a], self.0)
    }
}

/// The stars of the galaxy, even over the whole sky.
fn galaxy(count: u32, seed: u32) -> Vec<Point> {
    let mut dice = Dice(seed, 0);
    (0..count)
        .map(|_| {
            let up = dice.next() * 2.0 - 1.0;
            let around = dice.next() * std::f32::consts::TAU;
            let flat = (1.0 - up * up).sqrt();
            // Few stars are bright.
            let bright = dice.next().powi(6);
            let warm = dice.next();
            let color = Vec3::new(0.78, 0.86, 1.0).lerp(Vec3::new(1.0, 0.86, 0.70), warm * warm);
            Point {
                way: Vec3::new(flat * around.cos(), flat * around.sin(), up),
                wide: 0.0011 + 0.0016 * bright,
                light: color * (0.30 + 1.5 * bright),
            }
        })
        .collect()
}

/// A number from 0 to 1 for a corner of a grid.
fn lattice(at: [i32; 3], seed: u32) -> f32 {
    let mut mixed = seed;
    for part in at {
        mixed = (mixed ^ part as u32).wrapping_mul(0x9E37_79B1);
        mixed ^= mixed >> 15;
    }
    mixed = mixed.wrapping_mul(0x85EB_CA77);
    ((mixed ^ (mixed >> 13)) >> 8) as f32 / (1_u32 << 24) as f32
}

/// Smooth hills between the corners of a grid, from 0 to 1.
fn hills(at: Vec3, seed: u32) -> f32 {
    let low = at.floor();
    let share = (at - low).map(|part| part * part * (3.0 - 2.0 * part));
    let [x, y, z] = low.to_array().map(|part| part as i32);
    let corner = |a, b, c| lattice([x + a, y + b, z + c], seed);
    let mix = |a: f32, b: f32, share: f32| a + (b - a) * share;
    let edge = |b, c| mix(corner(0, b, c), corner(1, b, c), share.x);
    mix(
        mix(edge(0, 0), edge(1, 0), share.y),
        mix(edge(0, 1), edge(1, 1), share.y),
        share.z,
    )
}

/// Hills with smaller hills on them, from 0 to 1.
fn layered(at: Vec3, seed: u32, layers: u32) -> f32 {
    let (mut sum, mut most, mut share, mut at) = (0.0, 0.0, 1.0, at);
    for layer in 0..layers {
        sum += hills(at, seed.wrapping_add(layer)) * share;
        most += share;
        share *= 0.5;
        at *= 2.03;
    }
    sum / most
}

/// 0 below `low`, 1 above `high`, and a smooth step between them.
pub fn smooth(low: f32, high: f32, at: f32) -> f32 {
    let share = ((at - low) / (high - low)).clamp(0.0, 1.0);
    share * share * (3.0 - 2.0 * share)
}

/// The value of the small picture `haze` at a texel of a picture with `side`
/// texels along each edge.
fn between(haze: &[f32], x: usize, y: usize, side: usize) -> f32 {
    let place = |texel: usize| {
        let at = (texel as f32 + 0.5) / side as f32 * HAZE_SIDE as f32 - 0.5;
        let low = at.clamp(0.0, (HAZE_SIDE - 1) as f32);
        let first = low as usize;
        (first, (first + 1).min(HAZE_SIDE - 1), low.fract())
    };
    let ((x0, x1, across), (y0, y1, down)) = (place(x), place(y));
    let row =
        |y: usize| haze[y * HAZE_SIDE + x0] * (1.0 - across) + haze[y * HAZE_SIDE + x1] * across;
    row(y0) * (1.0 - down) + row(y1) * down
}
