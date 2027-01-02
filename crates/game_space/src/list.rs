//! The entries of the list from which `sky_bodies.wesl` draws the bodies.

use bevy::math::{Mat3, Quat, Vec3, Vec4};
use bevy::render::render_resource::ShaderType;
use kjk_game::scene::game_to_bevy;
use kjk_game::space_bodies::{FarCraft, MOST};
use kjk_game::space_sky::{AIR_SHOWN, Ball, Belt, Look, Point, Sun};

/// What a body is, as the shader numbers it.
const SUN: f32 = 0.0;
const BALL: f32 = 1.0;
const POINT: f32 = 2.0;
const HULL: f32 = 3.0;

/// The air is thinner by a factor of e at this share of its height, as in the shader.
const THINNER: f32 = 0.22;

/// How much of the light the air scatters on the way straight down, in the colour that it
/// scatters most.
const HAZE: f32 = 0.17;

/// The dust in the air scatters this share of that.
const DUST: f32 = 0.10;

/// A ship that is seen smaller than this is a point of light. The number is the sine of half the
/// angle.
const HULL_LEAST: f32 = 0.0008;

/// How wide the point of light of a ship is, as the tangent of half its angle.
const GLINT: f32 = 0.0016;

/// A ship that is a point of light has this colour. It is that of a hull in the light of a star.
const GLINT_LIGHT: Vec3 = Vec3::new(0.82, 0.86, 0.94);

/// A body as the shader reads it. All directions are along the axes of the world.
#[derive(Clone, Copy, Debug, Default, PartialEq, ShaderType)]
pub struct SkyBody {
    way: Vec4,
    sun: Vec4,
    axis_x: Vec4,
    axis_y: Vec4,
    axis_z: Vec4,
    light: Vec4,
    sunlight: Vec4,
    air: Vec4,
    ring_axis: Vec4,
    ring_color: Vec4,
}

/// All bodies.
#[derive(Clone, Debug, PartialEq, ShaderType)]
pub struct Skies {
    /// x is 1 when the scene is drawn as linear light.
    options: Vec4,
    pub bodies: [SkyBody; MOST],
}

impl Skies {
    pub fn new(is_linear: bool) -> Self {
        Self {
            options: Vec4::new(f32::from(u8::from(is_linear)), 0.0, 0.0, 0.0),
            bodies: [SkyBody::default(); MOST],
        }
    }
}

/// The star that lights the bodies.
#[derive(Clone, Copy)]
pub struct Star {
    /// The way to it, along the axes of the game.
    pub way: Vec3,
    pub color: Vec3,
}

/// A direction of the game in the world.
fn world(way: Vec3) -> Vec3 {
    game_to_bevy() * way
}

/// How strongly each colour is scattered by one radius of the thickest air. `height` is how high
/// the air is, in radii.
fn haze(color: Vec3, height: f32) -> Vec4 {
    let light = color.max(Vec3::ZERO).powf(2.2);
    let most = light.max_element().max(1e-4);
    let thick = HAZE / (height * THINNER);
    (light / most * thick).extend(DUST * thick)
}

impl SkyBody {
    /// The entry of a body with the look `look`.
    pub fn of(look: &Look, star: Star) -> Self {
        let entry = match look {
            Look::Sun(sun) => Self::sun(sun),
            Look::Ball(ball) => Self::ball(ball),
            Look::Belt(belt) => Self::belt(belt),
            Look::Point(point) | Look::Station { point, .. } => Self::point(point.clone()),
        };
        Self {
            sunlight: star.color.extend(0.0),
            ..entry
        }
    }

    fn sun(sun: &Sun) -> Self {
        Self {
            way: world(sun.way).extend(1.0 / sun.wide),
            sun: Vec3::Y.extend(SUN),
            light: sun.color.extend(sun.light.max(0.4)),
            ..Self::turned(Quat::IDENTITY)
        }
    }

    fn ball(ball: &Ball) -> Self {
        let height = ball.air * AIR_SHOWN;
        let mut body = Self::turned(ball.turned.as_quat());
        body.axis_x.w = height;
        body.axis_y.w = ball.clouds;
        // It gives the ring of each planet bands of its own.
        body.axis_z.w = (ball.seed & 0xffff) as f32 / 65_536.0;
        let ring = ball.ring.map(|ring| {
            let axis = world(ring.axis).extend(ring.inner);
            (axis, ring.color.powf(2.2).extend(ring.outer))
        });
        let (ring_axis, ring_color) = ring.unwrap_or((Vec4::ZERO, Vec4::ZERO));
        Self {
            way: world(ball.way).extend(ball.away),
            sun: world(ball.to_sun).extend(BALL),
            air: match height > 0.0 {
                true => haze(ball.air_color, height),
                false => Vec4::ZERO,
            },
            ring_axis,
            ring_color,
            ..body
        }
    }

    fn belt(belt: &Belt) -> Self {
        Self {
            way: world(belt.way).extend(belt.away),
            light: belt.color.extend(1.0),
            ..Self::turned(belt.turned.as_quat())
        }
    }

    fn point(point: Point) -> Self {
        Self {
            way: world(point.way).extend(1.0),
            sun: Vec3::Y.extend(POINT),
            light: point.light.extend(1.0),
            ..Self::default()
        }
    }

    /// The entry of the ship `far` with half of the width of its square, as a tangent. A ship that
    /// is still seen with a size is a box.
    pub fn hull(far: &FarCraft, star: Star) -> (Self, f32) {
        let sine = 1.0 / far.away;
        if sine < HULL_LEAST {
            let light = (sine / HULL_LEAST).sqrt();
            let point = Point {
                way: far.way,
                wide: GLINT,
                light: GLINT_LIGHT * light,
            };
            return (Self::point(point), GLINT);
        }
        let hull = Self {
            way: world(far.way).extend(far.away),
            sun: world(star.way).extend(HULL),
            light: far.half.extend(1.0),
            sunlight: star.color.extend(0.0),
            ..Self::turned(far.rot)
        };
        (hull, sine * 1.1)
    }

    /// An entry with the axes of a body that is turned by `turn`.
    fn turned(turn: Quat) -> Self {
        let axes = Mat3::from_quat(turn);
        Self {
            axis_x: world(axes.x_axis).extend(0.0),
            axis_y: world(axes.y_axis).extend(0.0),
            axis_z: world(axes.z_axis).extend(0.0),
            ..Self::default()
        }
    }
}
