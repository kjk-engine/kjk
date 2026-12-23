//! The night eye: the final picture as an eye used to the dark sees it
//! (`docs/SKY.md`, "The night eye"). The tonemap applies it in linear light,
//! under the screens (`rolloff.wesl`'s `night_eye`).
//!
//! An area with a calculated sky has it. How strong it is follows from the
//! light its suns, its moons and its soft light give now, so it is off by day
//! and comes by itself as the suns go down.

use bevy::prelude::*;
use bevy::render::extract_resource::{ExtractResource, ExtractResourcePlugin};

use crate::rolloff::LightingMode;
use crate::sky_now::{Reader, SkyNow, SkySet};
use crate::stored_fill::GAMMA;

/// The light of a sky (linear luminance on a surface that faces its suns) at
/// which the eye is wholly used to the dark, and at which not at all.
const DARK: f32 = 0.02;
const DAY: f32 = 0.16;
/// What the soft light counts for, which comes from the whole sky, and what a
/// moon does. An evening without a sun is brighter to the eye than a night
/// with a full moon.
const SOFT: f32 = 6.0;
const MOON: f32 = 0.1;
/// The height of a sun, as a sine, at which it gives no light any more, and
/// at which it gives all of it.
const SET: f32 = -0.01;
const UP: f32 = 0.06;
/// How bright the rods' light is shown against its own strength, chosen so
/// that a night keeps its darkness.
const SHOWN: f32 = 0.956;

/// What the tonemap takes: the strength and the colour the rods show.
#[derive(Resource, ExtractResource, Clone, Copy, Default, PartialEq, Debug)]
#[extract_app(bevy::render::RenderApp)]
pub struct NightEye {
    strength: f32,
    colour: Vec3,
}

impl NightEye {
    /// The two words of the tonemap's settings.
    pub fn words(&self) -> [u32; 2] {
        let quarters = (self.colour / 4.0).clamp(Vec3::ZERO, Vec3::ONE) * 255.0;
        let [r, g, b] = quarters.round().to_array().map(|part| part as u32);
        [self.strength.to_bits(), r | g << 8 | b << 16]
    }
}

fn luma(colour: Vec3) -> f32 {
    colour.dot(Vec3::new(0.2126, 0.7152, 0.0722))
}

fn smoothstep(from: f32, to: f32, value: f32) -> f32 {
    let t = ((value - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn follow(now: Res<SkyNow>, lighting: Option<Res<LightingMode>>, mut eye: ResMut<NightEye>) {
    let sky = now
        .calculated()
        .filter(|_| lighting.is_some_and(|mode| mode.enhanced()));
    let wanted = sky.map_or(NightEye::default(), |sky| {
        let linear =
            |stored: [f64; 3]| Vec3::from_array(stored.map(|part| part as f32)).powf(GAMMA);
        let suns = now.suns(Reader::NightEye);
        let light = suns
            .iter()
            .zip(&sky.lights)
            .map(|(sun, light)| {
                let counts = if light.moon { MOON } else { 1.0 };
                counts * luma(sun.colour) * smoothstep(SET, UP, sun.way.y)
            })
            .sum::<f32>()
            + SOFT * sky.soft_light.map_or(0.0, |soft| luma(linear(soft)));
        let colour = linear(sky.night_eye.colour);
        NightEye {
            strength: sky.night_eye.strength as f32 * (1.0 - smoothstep(DARK, DAY, light)),
            colour: colour * (SHOWN / luma(colour).max(1e-4)),
        }
    });
    eye.set_if_neq(wanted);
}

pub struct NightEyePlugin;

impl Plugin for NightEyePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<NightEye>()
            .add_plugins(ExtractResourcePlugin::<NightEye>::default())
            .add_systems(Update, follow.after(SkySet));
    }
}
