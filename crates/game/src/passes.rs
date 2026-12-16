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
