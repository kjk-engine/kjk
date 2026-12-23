//! Pluggable primary-window swapchain presenter seam for frame generation.
//!
//! Kept in its own submodule so `window/mod.rs` and `renderer/mod.rs` carry
//! only small call-site hooks when rebasing onto newer Bevy releases.

use alloc::boxed::Box;
use alloc::sync::Arc;
use bevy_ecs::prelude::Resource;

/// Per-frame data passed from `render_system` to a window's [`WindowPresenter`].
pub struct FrameGenPresentContext<'a> {
    pub device: &'a wgpu::Device,
    pub queue: &'a wgpu::Queue,
    pub surface: Arc<wgpu::Surface<'static>>,
    pub surface_config: &'a wgpu::SurfaceConfiguration,
    /// The offscreen texture rendered by Bevy's cameras this frame.
    pub scene_texture: &'a wgpu::Texture,
    /// Whether the window still needs its initial Wayland buffer commit.
    pub needs_initial_present: bool,
}

/// Intercepts the primary window's render target and presentation path when
/// frame generation is enabled.
///
/// When [`WindowPresenter::active`] returns `false`, Bevy executes its
/// standard direct swapchain acquire/present path untouched.
pub trait WindowPresenter: Send + Sync + 'static {
    /// Whether the presenter intercepts this frame's target and presentation.
    fn active(&self) -> bool;

    /// Whether the window's surface should be configured for frame generation
    /// (`COPY_DST` when supported, linear view alias, frame latency 1, and
    /// banning `PresentMode::Mailbox`).
    fn wants_fg_surface_config(&self) -> bool;

    /// Whether the presenter owns the window's native swapchain while active
    /// (e.g. a dedicated Vulkan present queue `Q_pres`), in which case Bevy
    /// unconfigures `wgpu`'s swapchain before calling `on_surface_configured`.
    fn owns_swapchain(&self) -> bool {
        false
    }

    /// Called before `surface.configure(...)` or window teardown so any
    /// presentation thread drains in-flight presents and drops acquired
    /// `SurfaceTexture`s cleanly.
    fn before_surface_reconfigure(&mut self, device: &wgpu::Device, queue: &wgpu::Queue);

    /// Called after `surface.configure(...)` (or after `wgpu`'s swapchain is
    /// unconfigured when `owns_swapchain()` is true) with the active config.
    fn on_surface_configured(
        &mut self,
        device: &wgpu::Device,
        surface: &Arc<wgpu::Surface<'static>>,
        config: &wgpu::SurfaceConfiguration,
    );

    /// Returns the offscreen texture, sRGB render view, and view format that
    /// Bevy's cameras should draw into for this frame.
    fn prepare_offscreen_target(
        &mut self,
        device: &wgpu::Device,
        config: &wgpu::SurfaceConfiguration,
    ) -> (wgpu::Texture, wgpu::TextureView, wgpu::TextureFormat);

    /// Presents the completed frame (either 2x paced interpolated + real, or
    /// 1x direct bypass). Returns `true` if the surface reported `Outdated` or
    /// `Lost` and should be reconfigured before the next frame.
    fn present(&mut self, ctx: FrameGenPresentContext<'_>) -> bool;
}

/// Optional render-world resource attaching a [`WindowPresenter`] to the
/// primary window.
#[derive(Resource, Default)]
pub struct PrimaryWindowPresenter(pub Option<Box<dyn WindowPresenter>>);

/// Calls that kjk's low latency mode makes around the render graph and the
/// primary window's present, to time each frame and to mark it for the
/// graphics driver.
pub trait RenderLatencyHooks: Send + Sync + 'static {
    /// Before the render graph runs.
    fn render_start(&self);
    /// After the frame's last submit on the render thread.
    fn render_end(&self, queue: &wgpu::Queue);
    /// Before the primary window's present. `handed_off` is true when a
    /// [`WindowPresenter`] takes the frame instead of a direct present.
    fn present_start(&self, handed_off: bool);
    /// After the primary window's present or hand-off.
    fn present_end(&self, handed_off: bool);
    /// Before the primary window's surface is configured, so the hooks can
    /// set what the next swapchain is created with.
    fn surface_configuring(&self, surface: &Arc<wgpu::Surface<'static>>);
    /// After the primary window's surface is configured: its swapchain may
    /// be a new one.
    fn surface_configured(&self, surface: &Arc<wgpu::Surface<'static>>);
}

/// Optional render-world resource with the [`RenderLatencyHooks`].
#[derive(Resource, Default, Clone)]
pub struct PrimaryWindowLatencyHooks(pub Option<Arc<dyn RenderLatencyHooks>>);

/// Adjusts a `SurfaceConfiguration` when frame generation is active:
/// - adds `COPY_DST` if supported by the surface,
/// - exposes the linear non-sRGB view alias so raw encoded values can be
///   composited without double-gamma encoding,
/// - bans `PresentMode::Mailbox` (which can silently drop interpolated frames),
///   selecting `Immediate` when supported and `Fifo` otherwise,
/// - keeps at least 2 frames of swapchain latency (triple buffering) so
///   dual-frame presentation does not stall `vkAcquireNextImageKHR`.
pub(crate) fn apply_fg_surface_config(
    config: &mut wgpu::SurfaceConfiguration,
    caps: &wgpu::SurfaceCapabilities,
) {
    if caps.usages.contains(wgpu::TextureUsages::COPY_DST) {
        config.usage |= wgpu::TextureUsages::COPY_DST;
    }
    let linear = config.format.remove_srgb_suffix();
    if linear != config.format && !config.view_formats.contains(&linear) {
        config.view_formats.push(linear);
    }
    if config.present_mode == wgpu::PresentMode::Mailbox {
        config.present_mode = if caps.present_modes.contains(&wgpu::PresentMode::Immediate) {
            wgpu::PresentMode::Immediate
        } else {
            wgpu::PresentMode::Fifo
        };
    } else if config.present_mode == wgpu::PresentMode::FifoRelaxed {
        config.present_mode = wgpu::PresentMode::Fifo;
    }
    config.desired_maximum_frame_latency = config.desired_maximum_frame_latency.max(2);
}
