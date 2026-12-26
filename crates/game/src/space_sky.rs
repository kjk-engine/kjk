//! The sky of a star system, painted from its records.
//!
//! [`Sky::seen_from`] looks up where the stars, the planets and the moons of a
//! system are at a moment of the galaxy's time, and how large each of them is
//! seen from a place. [`Sky::model`] paints them on the six sides of a box around
//! the camera (`asset_ja::sky`), with the stars of the galaxy and its clouds of
//! gas behind them. No file of a game is used.
//!
//! The picture is that of one moment. A planet that turns while the player looks
//! at it needs a model of its own.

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

/// Something bright that lights the bodies.
struct Sun {
    way: Vec3,
    /// The sine of half the angle that it is seen at.
    wide: f32,
    color: Vec3,
    light: f32,
}

/// A planet or a moon, seen from the place of the viewer.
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
struct Point {
    way: Vec3,
    /// How wide it is, as the tangent of half its angle.
    wide: f32,
    light: Vec3,
}

/// What a place in a star system has around it.
pub struct Sky {
    suns: Vec<Sun>,
    /// The nearest one comes last.
    balls: Vec<Ball>,
    points: Vec<Point>,
    haze: Vec3,
    seed: u32,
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

    /// The star that lights this place most, as the sun of a scene. It is far
    /// outside of any area, so its light comes from the same side everywhere.
    pub fn sun(&self) -> Option<level_data::area::Sun> {
        let bright = |sun: &Sun| sun.light * sun.wide * sun.wide;
        let sun = (self.suns.iter()).max_by(|a, b| bright(a).total_cmp(&bright(b)))?;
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
        let system = catalog.system(system)?;
        let look = catalog.look(system.record.look.as_deref());
        let plain = LookRecord::default();
        let look = look.map_or(&plain, |look| &look.record);
        let seed = system.id.0 as u32;
        let main = InternId::of(system.record.stars.first()?);
        let light_from = catalog.place_mm(main, galaxy_ms)?;

        let (mut suns, mut balls, mut points) = (Vec::new(), Vec::new(), galaxy(look.stars, seed));
        for id in &system.places {
            let (Some(place), Some(body)) = (catalog.place(*id), catalog.body(*id)) else {
                continue;
            };
            let at = catalog.place_mm(*id, galaxy_ms)?;
            let to = away(here, at);
            // The radius and the distance in millimetres.
            let (radius, distance) = (body.record.radius_km * 1e6, to.length());
            if distance <= radius {
                continue;
            }
            let way = (to / distance).as_vec3();
            let wide = (radius / distance) as f32;
            let look = catalog.look(body.record.look.as_deref());
            let look = look.map_or(&plain, |look| &look.record);
            let color = Vec3::from_array(look.color);
            let to_sun = away(at, light_from).normalize_or_zero().as_vec3();
            match place.kind {
                PlaceKind::Body(BodyKind::Star) => suns.push(Sun {
                    way,
                    wide,
                    color,
                    light: look.light,
                }),
                PlaceKind::Body(BodyKind::Planet | BodyKind::Moon) if wide < POINT => {
                    // As much of it is lit as of the moon at the same angle.
                    let lit = 0.5 - 0.5 * way.dot(to_sun);
                    points.push(Point {
                        way,
                        wide: 0.0018,
                        light: color * (0.35 + wide / POINT) * lit * 1.6,
                    });
                }
                PlaceKind::Body(BodyKind::Planet | BodyKind::Moon) => {
                    let ball = Ball {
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
                    };
                    balls.push((distance, ball));
                }
                _ => {}
            }
        }
        balls.sort_by(|(one, _), (other, _)| other.total_cmp(one));
        Some(Self {
            suns,
            balls: balls.into_iter().map(|(_, ball)| ball).collect(),
            points,
            haze: Vec3::from_array(look.haze_color),
            seed,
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
                let (own, seen) = self.light(way(share(x, side), share(y, side)));
                let gas = self.haze * between(&haze, x, y, side);
                let all = own + (stars[y * side + x] + gas) * seen;
                // A little noise hides the steps between two dark colours.
                let noise = lattice([x as i32, y as i32, 0], self.seed) - 0.5;
                texels.extend(
                    all.to_array()
                        .map(|part| (part.clamp(0.0, 1.0) * 255.0 + noise + 0.5) as u8),
                );
                texels.push(255);
            }
        }
        TextureIr {
            width: SKY_SIDE,
            height: SKY_SIDE,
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

fn turned(rotation: sim::DetQuat) -> DQuat {
    let [x, y, z, w] = rotation.unit();
    DQuat::from_xyzw(x, y, z, w)
}

impl Sun {
    fn light(&self, way: Vec3) -> Vec3 {
        let along = way.dot(self.way);
        if along <= 0.0 {
            return Vec3::ZERO;
        }
        // The distance from the middle in the widths of the star. A star that is
        // seen small glows as far as a larger one.
        let wide = self.wide.max(0.009);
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
fn smooth(low: f32, high: f32, at: f32) -> f32 {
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
