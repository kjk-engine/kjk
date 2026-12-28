//! The sky of a star system, painted from its records.
//!
//! [`Sky::seen_from`] looks up where the stars, the planets and the moons of a
//! system are at a moment of the galaxy's time, and how large each of them is
//! seen from a place. [`Sky::model`] paints them on the six sides of a box around
//! the camera (`asset_ja::sky`), with the stars of the galaxy and its clouds of
//! gas behind them. No file of a game is used.
//!
//! The picture is that of one moment. In open space the suns, the planets and the
//! moons are models of their own (`space_bodies`), and [`Sky::stars_of`] paints the
//! rest.
//!
//! Somebody who stands on a planet has the ground and the air around ([`Around`]). The air is
//! bright by day, so the stars are not seen then, and it is red where the star rises and sets.

use asset_odyssey::model::ModelIr;
use asset_odyssey::texture::{Encoding, TextureFacts, TextureIr};
use bevy::math::{DQuat, DVec3, Quat, Vec3};
use sim::InternId;
use space_api::records::{BodyKind, LookRecord};
use space_api::{PlaceKind, UniverseCatalog};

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
const AIR_SHOWN: f32 = 2.2;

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

/// How wide the picture of one body can be, as the tangent of half its angle.
const WIDEST: f32 = 2.5;

/// The smallest and the largest side of the picture of one body, in texels.
const BODY_SIDES: [u32; 2] = [16, 1_024];

/// The colour of the air and of the star's light when the star is at the horizon.
const DUSK: Vec3 = Vec3::new(1.0, 0.52, 0.26);

/// How dark the ground is at night, as a share of its colour by day.
const NIGHT_GROUND: f32 = 0.04;

/// The sky goes over into the ground between these heights above and below the horizon. The
/// number is the sine of the angle.
const HORIZON: f32 = 0.003;

/// Something bright that lights the bodies.
#[derive(Clone)]
struct Sun {
    way: Vec3,
    /// The sine of half the angle that it is seen at.
    wide: f32,
    color: Vec3,
    light: f32,
}

/// A planet or a moon, seen from the place of the viewer.
#[derive(Clone)]
struct Ball {
    way: Vec3,
    /// How far its middle is, in its own radii.
    away: f32,
    /// The direction from it to the star that lights it.
    to_sun: Vec3,
    /// How it has turned around itself.
    turned: DQuat,
    seed: u32,
    color: Vec3,
    second_color: Vec3,
    air_color: Vec3,
    /// How high the air is, in radii.
    air: f32,
    giant: bool,
}

/// A star of the galaxy or a planet that is far away.
#[derive(Clone)]
struct Point {
    way: Vec3,
    /// How wide it is, as the tangent of half its angle.
    wide: f32,
    light: Vec3,
}

/// A star, a planet or a moon, seen from a place in its star system.
#[derive(Clone)]
pub struct Body {
    pub id: InternId,
    /// How far away it is, in millimetres.
    pub distance: f64,
    look: Look,
}

#[derive(Clone)]
enum Look {
    Sun(Sun),
    Ball(Ball),
    Point(Point),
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
        let bright = |sun: &Sun| sun.light * sun.wide * sun.wide;
        (self.suns.iter()).max_by(|a, b| bright(a).total_cmp(&bright(b)))
    }

    /// The star that lights this place most, as the sun of a scene. It is far
    /// outside of any area, so its light comes from the same side everywhere.
    pub fn sun(&self) -> Option<level_data::area::Sun> {
        let sun = self.brightest()?;
        Some(level_data::area::Sun {
            at: (sun.way * SUN_AWAY).to_array(),
            colour: Vec3::ONE.lerp(sun.color, SUN_TINT).to_array(),
            multiplier: SUN_LIGHT,
            radius: SUN_AWAY * 100.0,
        })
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
        for body in bodies.into_iter().flatten() {
            match body.look {
                Look::Sun(sun) => sky.suns.push(sun),
                Look::Ball(ball) => balls.push((body.distance, ball)),
                Look::Point(point) => sky.points.push(point),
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
        let mut halo = Vec3::ZERO;
        for ball in self.balls.iter().rev() {
            match ball.hit(way) {
                Hit::Ground(light) => return (light + halo, 0.0),
                Hit::Air(light) => halo += light,
                Hit::Nothing => {}
            }
        }
        (
            self.suns.iter().fold(halo, |sum, sun| sum + sun.light(way)),
            1.0,
        )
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
    /// order of the records. A body that the viewer is inside of has an empty place. There are
    /// none for a system that no record describes.
    pub fn all(
        catalog: &UniverseCatalog,
        system: InternId,
        here: [i64; 3],
        galaxy_ms: u64,
    ) -> Option<Vec<Option<Self>>> {
        let system = catalog.system(system)?;
        let main = InternId::of(system.record.stars.first()?);
        let light_from = catalog.place_mm(main, galaxy_ms)?;
        let plain = LookRecord::default();
        let mut bodies = Vec::new();
        for id in &system.places {
            let (Some(place), Some(body)) = (catalog.place(*id), catalog.body(*id)) else {
                continue;
            };
            let at = catalog.place_mm(*id, galaxy_ms)?;
            let to = away(here, at);
            // The radius and the distance in millimetres.
            let (radius, distance) = (body.record.radius_km * 1e6, to.length());
            if distance <= radius {
                bodies.push(None);
                continue;
            }
            let way = (to / distance).as_vec3();
            let wide = (radius / distance) as f32;
            let look = catalog.look(body.record.look.as_deref());
            let look = look.map_or(&plain, |look| &look.record);
            let color = Vec3::from_array(look.color);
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
                        wide: 0.0018,
                        light: color * (0.35 + wide / POINT) * lit * 1.6,
                    })
                }
                PlaceKind::Body(BodyKind::Planet | BodyKind::Moon) => Look::Ball(Ball {
                    way,
                    away: (distance / radius) as f32,
                    to_sun,
                    turned: turned(body.turned(galaxy_ms)),
                    seed: id.0 as u32,
                    color,
                    second_color: Vec3::from_array(look.second_color),
                    air_color: Vec3::from_array(look.air_color),
                    air: look.air_km / body.record.radius_km as f32,
                    giant: body.record.radius_km > GIANT_KM,
                }),
                _ => continue,
            };
            bodies.push(Some(Self {
                id: *id,
                distance,
                look,
            }));
        }
        Some(bodies)
    }

    /// The same body for a viewer who leans, as in [`Sky::leaning`].
    pub fn leaning(mut self, lean: Quat) -> Self {
        match &mut self.look {
            Look::Sun(sun) => sun.way = lean * sun.way,
            Look::Point(point) => point.way = lean * point.way,
            Look::Ball(ball) => {
                ball.way = lean * ball.way;
                ball.to_sun = lean * ball.to_sun;
                ball.turned = lean.as_dquat() * ball.turned;
            }
        }
        self
    }

    /// The direction in which it is seen.
    pub fn way(&self) -> Vec3 {
        match &self.look {
            Look::Sun(sun) => sun.way,
            Look::Ball(ball) => ball.way,
            Look::Point(point) => point.way,
        }
    }

    /// Half of the width of its picture, as the tangent of the angle from its middle.
    pub fn half(&self) -> f32 {
        match &self.look {
            Look::Sun(sun) => (sun.shown() * GLOW_REACH).min(WIDEST),
            Look::Ball(ball) => {
                // The edge of the air, and a little room around it.
                let sine = ((1.0 + ball.air * AIR_SHOWN) / ball.away).min(0.92);
                (sine / (1.0 - sine * sine).sqrt() * 1.02 + 0.0005).min(WIDEST)
            }
            Look::Point(point) => point.wide * 1.5,
        }
    }

    /// The side of its picture in texels. A texel is as small as those of the sky's box.
    pub fn side(&self) -> u32 {
        let texels = (self.half() * SKY_SIDE as f32).ceil() as u32;
        let [least, most] = BODY_SIDES;
        texels.next_power_of_two().clamp(least, most)
    }

    /// By how many texels the picture of this body is wrong for `other`, which is the same body
    /// seen from another place. `arc` turns the direction of this one into that of the other.
    pub fn differs(&self, other: &Self, arc: Quat) -> f32 {
        // The picture grows with the body. Then its texels are too large, or more is seen of it.
        let grown = other.half() / self.half();
        let size = grown.max(1.0 / grown) - 1.0;
        let look = match (&self.look, &other.look) {
            (Look::Sun(_), Look::Sun(_)) => 0.0,
            (Look::Point(one), Look::Point(two)) => {
                let most = one.light.max_element().max(0.05);
                (one.light - two.light).abs().max_element() / most * 10.0
            }
            (Look::Ball(one), Look::Ball(two)) => {
                let shade = (arc * one.to_sun).angle_between(two.to_sun);
                let turn = (arc.as_dquat() * one.turned).angle_between(two.turned) as f32;
                // The picture has the width of the ball, so its half is about one radius.
                shade.max(turn) * self.side() as f32 * 0.5
            }
            _ => f32::INFINITY,
        };
        look.max(size * 6.0)
    }

    /// The light from the direction `way`, and how much of what is behind it is hidden. The light
    /// is already as strong as it is seen.
    fn light(&self, way: Vec3) -> (Vec3, f32) {
        let glow = |light: Vec3| {
            let light = light.clamp(Vec3::ZERO, Vec3::ONE);
            (light, light.max_element())
        };
        match &self.look {
            Look::Sun(sun) => glow(sun.light(way)),
            Look::Ball(ball) => match ball.hit(way) {
                Hit::Ground(light) => (light.clamp(Vec3::ZERO, Vec3::ONE), 1.0),
                Hit::Air(light) => glow(light),
                Hit::Nothing => (Vec3::ZERO, 0.0),
            },
            Look::Point(point) => {
                let along = way.dot(point.way).max(0.1);
                let far = (way / along - point.way).length() / point.wide;
                glow(point.light * (1.0 - far).max(0.0).powi(2))
            }
        }
    }

    /// Its picture with `side` texels along each edge. `turn` turns X to the right side of the
    /// picture and Y to its top. The picture is blended over what is behind the body.
    pub fn picture(&self, turn: Quat, side: u32) -> TextureIr {
        let (facing, right, top) = (self.way(), turn * Vec3::X, turn * Vec3::Y);
        let half = self.half();
        // A small body has a sharp edge between few texels, so each texel is looked at more often.
        let looks = if side <= 256 { 3 } else { 1 };
        let share = |texel: u32, look: u32| {
            let at = texel as f32 + (look as f32 + 0.5) / looks as f32;
            at / side as f32 * 2.0 - 1.0
        };
        let is_sun = matches!(self.look, Look::Sun(_));
        let mut texels = Vec::with_capacity((side * side * 4) as usize);
        for (y, x) in (0..side).flat_map(|y| (0..side).map(move |x| (y, x))) {
            let (mut light, mut hides) = (Vec3::ZERO, 0.0);
            for (down, across) in (0..looks).flat_map(|y| (0..looks).map(move |x| (y, x))) {
                let (across, down) = (share(x, across), share(y, down));
                let way = facing + (right * across - top * down) * half;
                let (own, own_hides) = self.light(way.normalize());
                // The glow of a star ends before the edge of the picture.
                let kept = if is_sun {
                    1.0 - smooth(0.6, 1.0, across.hypot(down))
                } else {
                    1.0
                };
                light += own * kept;
                hides += own_hides * kept;
            }
            let count = (looks * looks) as f32;
            let color = if hides > 0.0 { light / hides } else { light };
            let noise = lattice([x as i32, y as i32, 1], self.id.0 as u32) - 0.5;
            let byte = |part: f32| (part.clamp(0.0, 1.0) * 255.0 + noise + 0.5) as u8;
            let hides = hides / count;
            texels.extend(color.to_array().map(byte));
            texels.push(if hides > 0.0 { byte(hides) } else { 0 });
        }
        see_through(texture(side, texels))
    }

    /// The picture of a slot without a body.
    pub fn nothing() -> TextureIr {
        see_through(texture(4, [0, 0, 0, 0].repeat(16)))
    }
}

/// The picture with its alpha in use. What is around the body stays free then.
fn see_through(mut picture: TextureIr) -> TextureIr {
    picture.facts.alpha = true;
    picture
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

impl Sun {
    /// The sine of half the angle that its light comes from. A star that is seen small glows as
    /// far as a larger one.
    fn shown(&self) -> f32 {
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

impl Ball {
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
        if self.giant {
            let bent = own.z + (layered(own * 3.0, self.seed, 3) - 0.5) * 0.12;
            let bands = layered(Vec3::new(0.5, 0.5, bent * 7.0), self.seed ^ 0x77, 3);
            return self
                .color
                .lerp(self.second_color, smooth(0.25, 0.75, bands));
        }
        let land = layered(own * 2.4, self.seed, 5);
        let rough = 0.78 + 0.44 * layered(own * 9.0, self.seed ^ 0x31, 3);
        let mut color = self.color.lerp(self.second_color, smooth(0.46, 0.56, land)) * rough;
        if self.air > 0.0 {
            let clouds = layered(own * 3.6 + Vec3::splat(20.0), self.seed ^ 0x99, 5);
            color = color.lerp(Vec3::splat(0.92), smooth(0.54, 0.74, clouds) * 0.85);
        }
        color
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
