//! Names the render passes share: the system sets a pass runs in, which
//! other passes order themselves by, and the marks a camera carries when it
//! draws a pass. The passes themselves are rendering's.

use bevy::prelude::*;
use bevy::render::extract_component::ExtractComponent;

/// System set grouping `ssr::pass` between `main_opaque_pass_3d` and transparents.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct SsrPass;

/// Marks a single-sample linear HDR scene camera eligible for Screen-Space Reflections.
#[derive(Component, ExtractComponent, Clone, Copy)]
#[extract_app(bevy::render::RenderApp)]
pub struct SsrEnabled;

/// System set grouping `volumetrics::pass` between `MainPass` and `EarlyPostProcess`.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct VolumetricsPass;

/// Marks a single-sample linear HDR scene camera eligible for volumetric scattering.
#[derive(Component, ExtractComponent, Clone, Copy)]
#[extract_app(bevy::render::RenderApp)]
pub struct VolumetricsEnabled;

/// The eyes that adapt (`game_eyes`). What bends or veils the finished picture
/// runs before it, and the bloom after it.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct EyesPass;

/// Marks a scene camera that draws the ray-traced direct light (`rt_direct`).
#[derive(Component, ExtractComponent, Clone, Copy)]
#[extract_app(bevy::render::RenderApp)]
pub struct RtDirectEnabled;

/// Marks the one scene camera whose view updates the DDGI volume, so the probe update runs
/// once per frame and not again for every overlay camera.
#[derive(Component, ExtractComponent, Clone, Copy)]
#[extract_app(bevy::render::RenderApp)]
pub struct RtGiEnabled;

/// System set grouping `legacy_blend` pass execution before `heat_haze` gives back.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct LegacyBlendDrawn;

/// Marks a single-sample linear HDR scene camera that routes legacy
/// non-depth-writing transparents through the two-texture composite pass.
#[derive(Component, ExtractComponent, Clone, Copy)]
#[extract_app(bevy::render::RenderApp)]
pub struct LinearLegacyBlend;

/// Optional tight local-space bounds for dynamic `NoFrustumCulling` meshes
/// (`QuadList`, particle sprays, saber trails).
#[derive(Component, Clone, Copy, Debug, Default, PartialEq)]
pub enum DynamicLegacyBounds {
    /// Bounds are not tracked; conservatively treat as full viewport.
    #[default]
    Unbounded,
    /// Mesh holds no visible triangles this frame and contributes nothing.
    Empty,
    /// Mesh stays within this local-space AABB.
    Box(bevy::camera::primitives::Aabb),
}

/// Computes an `Aabb` enclosing `positions`, or `None` when empty.
pub fn aabb_from_positions(positions: &[[f32; 3]]) -> Option<bevy::camera::primitives::Aabb> {
    let first = *positions.first()?;
    let mut low = Vec3::from_array(first);
    let mut high = low;
    for &p in &positions[1..] {
        let v = Vec3::from_array(p);
        low = low.min(v);
        high = high.max(v);
    }
    Some(bevy::camera::primitives::Aabb::from_min_max(low, high))
}

/// The systems that draw the particles at half size and lay them over the
/// frame. The distortions drawn after the transparent pass (`heat_haze`)
/// come after them, as they came after the particles before.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct ParticlesDrawn;

/// Exact render-resolution coverage mask (`R8Unorm`, `ViewTarget` extent) of
/// legacy non-depth-writing transparents drawn this frame, published for
/// temporal upscalers (FSR 3.1 `transparency_and_composition`).
///
/// Absent for a view on frames where no legacy transparents were drawn, so
/// callers fall back to a zero mask at zero bandwidth cost.
#[derive(Resource, Default)]
pub struct LegacyTransparencyMasks(
    std::sync::Mutex<
        std::collections::HashMap<
            bevy::render::view::RetainedViewEntity,
            bevy::render::render_resource::Texture,
        >,
    >,
);

impl LegacyTransparencyMasks {
    pub fn clear_view(&self, key: bevy::render::view::RetainedViewEntity) {
        self.0
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .remove(&key);
    }

    pub fn set_view(
        &self,
        key: bevy::render::view::RetainedViewEntity,
        tex: bevy::render::render_resource::Texture,
    ) {
        self.0
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .insert(key, tex);
    }

    /// Lets go of the masks of cameras that are gone (`view_cache`). A
    /// camera's own pass clears its mask only while the camera is there.
    pub(crate) fn prune(&self, views: &crate::view_cache::LiveViews) {
        let mut masks = self.0.lock().unwrap_or_else(|poison| poison.into_inner());
        crate::view_cache::prune(&mut *masks, Some(views));
    }

    #[cfg_attr(not(feature = "fsr"), allow(dead_code))]
    pub(crate) fn get(&self, key: bevy::render::view::RetainedViewEntity) -> Option<wgpu::Texture> {
        self.0
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .get(&key)
            .map(|t| wgpu::Texture::clone(t))
    }
}
