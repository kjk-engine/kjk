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
