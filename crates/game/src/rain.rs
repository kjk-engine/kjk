//! Rain exposure: how much of the sky's rain reaches a point, from 0 (under
//! a roof or a parked ship) to 1 (open sky). Falling rain, splashes, wet
//! surfaces and puddles all ask it, so they agree on where it rains.
//!
//! The CPU side is `RainExposure::at`; the shader side is `rain_exposure` in
//! `odyssey.wesl`. Both answer 1 everywhere for now. A rain occlusion map
//! (a top-down depth picture of the area) will answer them both.

use bevy::prelude::*;

/// What the CPU asks before it places rain, a splash or a drip.
#[derive(Resource, Default)]
pub struct RainExposure;

impl RainExposure {
    /// The share of the rain that reaches `world`, a point in Bevy space.
    pub fn at(&self, _world: Vec3) -> f32 {
        1.0
    }
}

pub struct RainPlugin;

impl Plugin for RainPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<RainExposure>();
    }
}
