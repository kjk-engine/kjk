//! Copies the prints of creatures (`kjk_game::creature_prints`) to the
//! graphics card, before any camera draws.

use std::sync::Arc;

use bevy::prelude::*;
use bevy::render::RenderApp;
use bevy::render::extract_resource::ExtractResourcePlugin;
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::{Extent3d, Origin3d, TexelCopyBufferLayout, TexelCopyTextureInfo, TextureAspect};
use bevy::render::renderer::{RenderGraph, RenderGraphSystems, RenderQueue};
use bevy::render::texture::GpuImage;
use kjk_game::creature_prints::{
    INDEX_SIDE, PRINT_INDEX, PRINT_TILES, PrintUploads, TILE_SIDE, TILES_ACROSS,
};

pub struct CreaturePrintsPlugin;

impl Plugin for CreaturePrintsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PrintUploads>()
            .add_plugins(ExtractResourcePlugin::<PrintUploads>::default());
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app.init_resource::<Waiting>().add_systems(
            RenderGraph,
            copy.in_set(RenderGraphSystems::Render)
                .before(bevy::core_pipeline::schedule::camera_driver),
        );
    }
}

/// What the pictures still lack, kept until they are there.
#[derive(Resource, Default)]
struct Waiting {
    /// The frame and the area that the last uploads were of.
    of: (u32, u32),
    index: Vec<([u32; 2], u32)>,
    tiles: Vec<(usize, Arc<Vec<u8>>)>,
}

fn copy(
    uploads: Option<Res<PrintUploads>>,
    images: Res<RenderAssets<GpuImage>>,
    queue: Res<RenderQueue>,
    mut waiting: ResMut<Waiting>,
) {
    let Some(uploads) = uploads else { return };
    if waiting.of != (uploads.frame, uploads.area) {
        if waiting.of.1 != uploads.area {
            *waiting = Waiting::default();
        }
        waiting.of = (uploads.frame, uploads.area);
        waiting.index.extend(&uploads.index);
        for (slot, texels) in &uploads.tiles {
            waiting.tiles.retain(|(s, _)| s != slot);
            waiting.tiles.push((*slot, texels.clone()));
        }
    }
    if waiting.index.is_empty() && waiting.tiles.is_empty() {
        return;
    }
    let (Some(tiles), Some(index)) = (images.get(&PRINT_TILES), images.get(&PRINT_INDEX)) else {
        return;
    };
    if index.texture.width() != INDEX_SIDE as u32 {
        return;
    }
    let write = |image: &GpuImage, [x, y]: [u32; 2], side: u32, texel: u32, bytes: &[u8]| {
        queue.write_texture(
            TexelCopyTextureInfo {
                texture: &image.texture,
                mip_level: 0,
                origin: Origin3d { x, y, z: 0 },
                aspect: TextureAspect::All,
            },
            bytes,
            TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(side * texel),
                rows_per_image: None,
            },
            Extent3d {
                width: side,
                height: side,
                depth_or_array_layers: 1,
            },
        );
    };
    let side = TILE_SIDE as u32;
    for (slot, texels) in waiting.tiles.drain(..) {
        let at = [slot % TILES_ACROSS, slot / TILES_ACROSS].map(|n| n as u32 * side);
        write(tiles, at, side, 4, &texels);
    }
    for (cell, number) in waiting.index.drain(..) {
        write(index, cell, 1, 4, &number.to_le_bytes());
    }
}
