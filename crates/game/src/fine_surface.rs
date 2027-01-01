//! The fine surface of garments and weapons: the threads of cloth, the grain
//! of leather, and the fine scratches of paint and metal (docs/TEXTURE-MAPS.md,
//! "Fine surface of cloth, leather, paint and metal").
//!
//! An outfit's texture has about 11 texels per centimetre, so it cannot hold
//! a thread. Four small pictures hold these details in place of it, and they
//! repeat over the surface (`picture`). The program works them out from
//! formulas at its first start and keeps them in the store. The alpha of a
//! texture's `_rm` map names the picture of each texel (`Family::alpha`), and
//! keys in that map's TXI give the texture's size in metres
//! (`material_maps::MaterialLook::fine_metres`). The shader part is
//! `odyssey_fine.wesl`.

use bevy::asset::{RenderAssetUsages, uuid_handle};
use bevy::prelude::*;
use bevy::render::render_resource::{
    Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension,
};

mod picture;

pub use picture::{Family, LEVELS, SIDE, level_bytes, levels};

/// The four pictures as one texture with a layer for each `Family`.
pub const FINE_SURFACE: Handle<Image> = uuid_handle!("b1d0a5c4-6e0f-4a3b-9c57-2f8e41d7a6e2");

/// The pictures' name in the store. A change of the formulas needs a new one.
const STORED_AS: &str = "fine-surface-512-v3";

/// The four pictures from the store, or newly worked out and stored.
pub fn load_or_build() -> Image {
    let store = store::Store::open();
    let key = store::Key::of(STORED_AS, &[]);
    let whole = level_bytes() * Family::ALL.len();
    if let Some(store) = &store
        && let Some(bytes) = store.get("cache/skin-textures-v1", &key)
        && bytes.len() == whole
    {
        return image(bytes);
    }
    let start = std::time::Instant::now();
    let bytes: Vec<u8> = std::thread::scope(|scope| {
        let work = Family::ALL.map(|family| scope.spawn(move || levels(family).0));
        work.into_iter()
            .flat_map(|one| one.join().expect("a picture of the fine surface"))
            .collect()
    });
    info!(
        "fine surface: worked out its pictures in {:.0} ms",
        start.elapsed().as_secs_f64() * 1000.0
    );
    if let Some(store) = &store {
        let _ = store.put("cache/skin-textures-v1", &key, &bytes);
    }
    image(bytes)
}

fn image(bytes: Vec<u8>) -> Image {
    let mut image = Image::new_uninit(
        Extent3d {
            width: SIDE as u32,
            height: SIDE as u32,
            depth_or_array_layers: Family::ALL.len() as u32,
        },
        TextureDimension::D2,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.data = Some(bytes);
    image.texture_descriptor.mip_level_count = LEVELS;
    image.texture_view_descriptor = Some(TextureViewDescriptor {
        dimension: Some(TextureViewDimension::D2Array),
        ..default()
    });
    image
}
