//! The falls for the water system: the ground their spray wets, which the
//! water field adds to its wetness measure. The falls themselves are found
//! by `kjk_game::falls`, which the renderer draws.

use bevy::math::{Vec2, Vec4};

use kjk_game::viewer::LoadedScene;
use kjk_game::water_files::{Role, WaterFiles};

/// A place that a fall keeps wet, seen from above in Bevy's xz.
#[derive(Clone, Copy, Debug)]
pub enum WetZone {
    /// `base` is the height (Bevy's y) its wetness rises from, which the
    /// wet ground's `rise_m` tapers above.
    Circle {
        centre: Vec2,
        radius: f32,
        wetness: f32,
        base: f32,
    },
    Box {
        min: Vec2,
        max: Vec2,
        wetness: f32,
        base: f32,
    },
}

/// The falls of an area.
#[derive(Clone, Debug, Default)]
pub struct Falls {
    found: kjk_game::falls::Falls,
    wet: Vec<WetZone>,
}

impl Falls {
    /// The places the falls keep wet, which the water field adds to its
    /// wetness measure.
    pub fn wet_zones(&self) -> &[WetZone] {
        &self.wet
    }

    /// Whether a body of water at `height` (metres), whose outline seen from
    /// above lies in `bounds` (min x, min z, max x, max z in Bevy's xz), is
    /// one the falls draw in the water system's place. None is yet: the
    /// water at the falls' feet is the water system's like any other.
    pub fn takes_over(&self, _height: f32, _bounds: Vec4) -> bool {
        false
    }
}

/// The falls of `scene`, from its water files: a texture the map names
/// `fall` is a fall, one it gives any other role is not, and the finder's
/// signals decide the rest.
pub fn find(scene: &LoadedScene, files: &WaterFiles) -> Falls {
    let found = kjk_game::falls::find(scene, |texture| {
        files.role_of(texture).map(|role| role == Role::Fall)
    });
    let wet = (found.wet_zones().into_iter())
        .map(|zone| WetZone::Circle {
            centre: Vec2::new(zone.at.x, zone.at.z),
            radius: zone.radius,
            wetness: zone.wetness,
            base: zone.at.y,
        })
        .collect();
    Falls { found, wet }
}
