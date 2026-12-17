//! The falls: each fall of an area, its foot on the pool below, and the
//! wet ground around it. The waterfall work owns this module, and its
//! `find` takes the place of this first form, which finds no fall.

use bevy::math::Vec2;

use kjk_game::viewer::LoadedScene;
use kjk_game::water_files::WaterFiles;

/// A place that a fall keeps wet, seen from above in Bevy's xz.
#[derive(Clone, Copy, Debug)]
pub enum WetZone {
    Circle { centre: Vec2, radius: f32, wetness: f32 },
    Box { min: Vec2, max: Vec2, wetness: f32 },
}

/// The falls of an area.
#[derive(Clone, Debug, Default)]
pub struct Falls {
    wet: Vec<WetZone>,
}

impl Falls {
    /// The places the falls keep wet, which the water field adds to its
    /// wetness measure.
    pub fn wet_zones(&self) -> &[WetZone] {
        &self.wet
    }
}

/// The falls of `scene`, from its water files.
pub fn find(_scene: &LoadedScene, _files: &WaterFiles) -> Falls {
    Falls::default()
}
