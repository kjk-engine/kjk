//! The map of the distances to an area's lines, from a ground file's
//! `[line_map]` table: long cracks that run across the whole ground without
//! a repeat, which no tiled picture can hold.
//!
//! ```toml
//! [line_map]
//! # The picture, next to the file. Red and green are the way to the nearest
//! # point of a line along game X and Y, from -reach_m to reach_m. Blue is the
//! # distance to it, from 0 to far_m. Alpha is the line's strength, from 0 to 2.
//! picture = "lines.png"
//! # The game X and Y of the picture's first row and column, and its size.
//! corner = [100, 40]
//! size_m = [162, 165]
//! reach_m = 0.32
//! far_m = 2.55
//! # A crack of full strength: its width, its depth as a share of the
//! # relief, and how much of its length dust fills.
//! width_m = 0.045
//! depth = 0.5
//! fill = 0.5
//! # The colour of its floor.
//! floor = [0.10, 0.06, 0.03]
//! # The ground beside it: how wide the band is, its colour's factors, and
//! # how many times the differences in its relief grow, so its plates lift.
//! band_m = 0.4
//! band = [1.1, 1.1, 1.15]
//! lift = 1.7
//! # The ground further than middle_m from every line, and its factors.
//! middle_m = 0.6
//! middle = [1.0, 1.0, 1.0]
//! # The layer whose share of the ground also fills the cracks with dust
//! # (none when left out).
//! dust_layer = "worn"
//! ```
//!
//! A distance alone is over 0 on both sides of a line, so blending it
//! between texels loses the line itself. The way to the line passes through
//! 0 there, which keeps a crack thinner than a texel sharp.

use std::path::Path;
use std::sync::Arc;

use bevy::asset::uuid_handle;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use serde::Deserialize;

/// The loaded area's map, one blank texel without one.
pub const GROUND_LINES: Handle<Image> = uuid_handle!("3d7be0a4-58c1-4f29-b6d3-92e41c70a8f5");

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LineMapToml {
    picture: String,
    corner: [f32; 2],
    size_m: [f32; 2],
    reach_m: f32,
    far_m: f32,
    width_m: f32,
    depth: f32,
    fill: f32,
    floor: [f32; 3],
    band_m: f32,
    band: [f32; 3],
    middle_m: f32,
    middle: [f32; 3],
    #[serde(default = "default_lift")]
    lift: f32,
    dust_layer: Option<String>,
}

fn default_lift() -> f32 {
    1.0
}

/// A ground file's `[line_map]`.
#[derive(Clone, Debug, PartialEq)]
pub struct LineMap {
    size: UVec2,
    texels: Arc<Vec<u8>>,
    rows: [Vec4; 6],
}

impl LineMap {
    /// The table `table` of the ground file in `folder`, whose layers are
    /// named `layers`.
    pub(crate) fn read(
        table: LineMapToml,
        folder: &Path,
        layers: &[&str],
    ) -> Result<LineMap, String> {
        let numbers = [
            ("reach_m", table.reach_m),
            ("far_m", table.far_m),
            ("width_m", table.width_m),
            ("band_m", table.band_m),
            ("middle_m", table.middle_m),
            ("lift", table.lift),
            ("size_m", table.size_m[0].min(table.size_m[1])),
        ];
        for (name, v) in numbers {
            if !(v.is_finite() && v > 0.0) {
                return Err(format!("`[line_map]`: `{name}` is over 0"));
            }
        }
        for (name, v) in [("depth", table.depth), ("fill", table.fill)] {
            if !(0.0..=1.0).contains(&v) {
                return Err(format!("`[line_map]`: `{name}` is from 0 to 1"));
            }
        }
        let dust_layer = match &table.dust_layer {
            None => 0,
            Some(name) => {
                1 + layers
                    .iter()
                    .position(|l| l == name)
                    .ok_or_else(|| format!("`[line_map]`: no layer is named `{name}`"))?
            }
        };
        let (size, texels) = read_picture("[line_map]", &folder.join(&table.picture))?;
        let colour = |c: [f32; 3], w: f32| {
            let [r, g, b] = c.map(|v| v.clamp(0.0, 4.0));
            Vec4::new(r, g, b, w)
        };
        Ok(LineMap {
            size,
            texels: Arc::new(texels),
            rows: [
                Vec4::new(
                    table.corner[0],
                    table.corner[1],
                    1.0 / table.size_m[0],
                    1.0 / table.size_m[1],
                ),
                Vec4::new(table.width_m, table.depth, table.fill, table.band_m),
                colour(table.floor, table.reach_m),
                colour(table.band, table.far_m),
                colour(table.middle, table.middle_m),
                Vec4::new(table.lift, dust_layer as f32, 0.0, 0.0),
            ],
        })
    }

    /// `GroundParams::lines`.
    pub fn rows(&self) -> [Vec4; 6] {
        self.rows
    }

    /// The map as the shaders read it (`ground_lines`, binding 84).
    pub fn image(&self) -> Image {
        texture(self.size, self.texels.to_vec())
    }
}

/// The size and the RGBA texels of the picture `file` that `table` names.
pub(crate) fn read_picture(table: &str, file: &Path) -> Result<(UVec2, Vec<u8>), String> {
    let picture = image::open(file)
        .map_err(|e| format!("`{table}`: {}: {e}", file.display()))?
        .to_rgba8();
    Ok((
        UVec2::new(picture.width(), picture.height()),
        picture.into_raw(),
    ))
}

/// One blank texel, for an area without a map.
pub fn no_lines() -> Image {
    texture(UVec2::ONE, vec![0; 4])
}

fn texture(size: UVec2, texels: Vec<u8>) -> Image {
    let mut image = Image::new_uninit(
        Extent3d {
            width: size.x,
            height: size.y,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        TextureFormat::Rgba8Unorm,
        bevy::asset::RenderAssetUsages::RENDER_WORLD,
    );
    image.data = Some(texels);
    image
}
