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
//! FSR can fail. The FSR thread turns a panic into an error, and a context
//! that cannot be made, a job that fails and a thread that stopped all count
//! as a failure (`FsrStatus`). The scene camera then draws with TAA or kjk's
//! own upscaler at FSR's size for the rest of the run (`temporal::choose`).
//! The player is told once, and the anti-aliasing row in Options marks the
//! FSR choices as failed. The saved setting stays as the player chose it.
//! Picking FSR again in Options tries it once more. Until FSR's first
//! context is made, the camera also draws with kjk's upscaler
//! (`FsrStarting`), so the smaller frame never stays in the window's corner.
//!
//! `KJK_FSR_FP16=off` makes the thread use FSR's 32-bit shaders on a card
//! that has 16-bit ones. `KJK_FSR_COPY=1` makes FSR's context only as large
//! as the drawn frame, and copies the drawn frame into a texture of that
//! size each frame. `KJK_FSR_VERSION=2` runs the port's FSR 2 instead of
//! its FSR 3.1 upscaler. `KJK_FSR_FAIL=1` makes the context fail, to test
//! what the player sees then.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use bevy::prelude::*;

use crate::temporal::Scale;

#[cfg(feature = "fsr")]
mod render;
#[cfg(feature = "fsr")]
mod tell;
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

/// On a scene camera that FSR will draw for once its context is made. The
/// camera draws with kjk's own upscaler at the same size until then. The
/// render world asks the FSR thread for the context the camera needs.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct FsrStarting(pub Scale);

/// How FSR stands in this run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FsrNow {
    /// The FSR thread has made the context for the frame the camera draws.
    Ready,
    /// The context is being made.
    Starting,
    /// FSR failed (`FsrStatus::failure`).
    Failed,
}

/// Why FSR failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FsrFailure {
    /// FSR failed while it made a context. Otherwise it failed after it had
    /// drawn, or its thread stopped.
    pub at_start: bool,
    /// The error or the panic, with the place in the source of a panic.
    pub reason: String,
}

/// How FSR stands, shared by the main world and the render world. The render
/// world says when the context is ready and when FSR fails. The main world
/// chooses what the camera draws with from it.
#[derive(Resource, Clone, Default)]
pub struct FsrStatus(Arc<Shared>);

// A build without FSR has no FSR thread and does not read the status.
#[cfg_attr(not(feature = "fsr"), allow(dead_code))]
#[derive(Default)]
struct Shared {
    ready: AtomicBool,
    failure: Mutex<Option<FsrFailure>>,
    /// How many times FSR has failed in this run.
    failures: AtomicU32,
    /// Raised each time the player picks FSR again after a failure. The
    /// render world asks for its context anew when it changes.
    attempt: AtomicU32,
}

#[cfg_attr(not(feature = "fsr"), allow(dead_code))]
impl FsrStatus {
    fn failure_slot(&self) -> std::sync::MutexGuard<'_, Option<FsrFailure>> {
        self.0
            .failure
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn now(&self) -> FsrNow {
        if self.failure_slot().is_some() {
            FsrNow::Failed
        } else if self.0.ready.load(Ordering::Acquire) {
            FsrNow::Ready
        } else {
            FsrNow::Starting
        }
    }

    /// Why FSR failed, while it stands failed.
    pub fn failure(&self) -> Option<FsrFailure> {
        self.failure_slot().clone()
    }

    /// How many times FSR has failed in this run.
    pub fn failures(&self) -> u32 {
        self.0.failures.load(Ordering::Acquire)
    }

    /// FSR failed. A failure while FSR already stands failed is not counted.
    pub fn fail(&self, at_start: bool, reason: String) {
        let mut slot = self.failure_slot();
        if slot.is_none() {
            *slot = Some(FsrFailure { at_start, reason });
            self.0.ready.store(false, Ordering::Release);
            self.0.failures.fetch_add(1, Ordering::AcqRel);
        }
    }

    /// The player picked FSR again. A failed FSR is tried once more.
    pub fn retry(&self) {
        let mut slot = self.failure_slot();
        if slot.take().is_some() {
            self.0.attempt.fetch_add(1, Ordering::AcqRel);
        }
    }

    fn set_ready(&self, ready: bool) {
        self.0.ready.store(ready, Ordering::Release);
    }

    fn attempt(&self) -> u32 {
        self.0.attempt.load(Ordering::Acquire)
    }
}
