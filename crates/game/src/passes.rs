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

/// Makes the graphics card finish every command before this one, and empty
/// its caches, before it starts any command after it. wgpu's own barriers
/// name only the textures and buffers that change their use. Only Vulkan
/// needs it, so it does nothing on the other backends.
pub fn full_barrier(ctx: &mut bevy::render::renderer::RenderContext) {
    #[cfg(any(windows, target_os = "linux"))]
    {
        use ash::vk::{AccessFlags, DependencyFlags, MemoryBarrier, PipelineStageFlags};
        use wgpu::hal::api::Vulkan;

        let device = ctx.render_device().wgpu_device().clone();
        // SAFETY: the device is only used to record a command, while `device`
        // keeps it alive.
        let Some(raw) = (unsafe { device.as_hal::<Vulkan>() }).map(|hal| hal.raw_device().clone())
        else {
            return;
        };
        // wgpu does not allow raw commands in an encoder that also has its own.
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("full_barrier"),
        });
        let access = AccessFlags::MEMORY_READ | AccessFlags::MEMORY_WRITE;
        // SAFETY: the encoder is fresh and outside a render pass, and a memory
        // barrier names no resource.
        unsafe {
            encoder.as_hal_mut::<Vulkan, _, _>(|encoder| {
                let Some(encoder) = encoder else { return };
                raw.cmd_pipeline_barrier(
                    encoder.raw_handle(),
                    PipelineStageFlags::ALL_COMMANDS,
                    PipelineStageFlags::ALL_COMMANDS,
                    DependencyFlags::empty(),
                    &[MemoryBarrier::default()
                        .src_access_mask(access)
                        .dst_access_mask(access)],
                    &[],
                    &[],
                );
            });
        }
        ctx.add_command_buffer(encoder.finish());
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    let _ = ctx;
}
