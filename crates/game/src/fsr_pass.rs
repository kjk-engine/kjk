//! AMD FSR 3.1 upscaling (`Upscaler::Fsr`), through the `sp-fidelity`
//! port of AMD's FidelityFX SDK and its wgpu backend.
//!
//! The scene camera draws a smaller frame into the top left corner of the
//! window-sized main texture, as it does under kjk's own upscaler
//! (`upscale`). FSR then writes the window-sized frame into the view's other
//! main texture. Bloom, the roll-off, the sharpening, the HUD and the
//! screens all draw after it, at the window's size.
//!
//! The port's backend is not `Send`, so it cannot live in the render world.
//! One thread (`worker`) owns the backend, the context and the context's
//! three shared textures. The render world sends that thread a request for
//! each frame and waits for the command buffer it records (`render`).
//!
//! `KJK_FSR_FP16=off` makes the thread use FSR's 32-bit shaders on a card
//! that has 16-bit ones. `KJK_FSR_COPY=1` makes FSR's context only as large
//! as the drawn frame, and copies the drawn frame into a texture of that
//! size each frame. `KJK_FSR_VERSION=2` runs the port's FSR 2 instead of
//! its FSR 3.1 upscaler.

use bevy::prelude::*;

use crate::temporal::Scale;

#[cfg(feature = "fsr")]
mod render;
#[cfg(feature = "fsr")]
mod worker;

#[cfg(feature = "fsr")]
pub(crate) use render::FsrPlugin;

/// On a scene camera FSR draws for: the size it draws at, and whether FSR
/// drops its history this frame.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct Fsr {
    pub scale: Scale,
    pub reset: bool,
}
