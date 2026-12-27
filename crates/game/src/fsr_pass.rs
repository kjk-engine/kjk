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
//! FSR's context and its textures take hundreds of megabytes of video memory
//! at a large window. The render world tells the FSR thread to destroy the
//! context once the player has picked another choice than FSR and no scene
//! camera draws with FSR or waits for it (`Contexts::let_go`). Picking FSR
//! again makes a new context.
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
pub use render::FsrPlugin;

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
    /// Whether the FSR thread keeps a context, or is making one.
    holds_context: AtomicBool,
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

    /// Whether the FSR thread keeps a context, or is making one. A bug
    /// report's dump shows it, so that a context kept after the player left
    /// FSR can be seen.
    pub fn holds_context(&self) -> bool {
        self.0.holds_context.load(Ordering::Acquire)
    }

    fn set_holds_context(&self, holds: bool) {
        self.0.holds_context.store(holds, Ordering::Release);
    }
}

/// What the render world knows of the FSR thread's context: the context it
/// asked for last, the one the thread has made, and the answers still to
/// come. It is kept apart from the thread and its keys, so that a probe can
/// follow it without a GPU (`release_probes`).
#[cfg_attr(not(feature = "fsr"), allow(dead_code))]
#[derive(Debug)]
struct Contexts<K> {
    /// The context last asked for.
    asked: Option<K>,
    /// The context the thread has made.
    ready: Option<K>,
    /// Whether the thread may keep a context: a context was asked for since
    /// the last one was let go.
    held: bool,
    /// Requests for a context that the thread has not answered yet.
    unanswered: u32,
    /// How many of the unanswered requests were sent before the context was
    /// let go. The thread answers in the order it was asked, so the next
    /// answers are theirs, and they are dropped.
    stale: u32,
}

impl<K> Default for Contexts<K> {
    fn default() -> Self {
        Self {
            asked: None,
            ready: None,
            held: false,
            unanswered: 0,
            stale: 0,
        }
    }
}

#[cfg_attr(not(feature = "fsr"), allow(dead_code))]
impl<K: Copy + PartialEq> Contexts<K> {
    /// Asks for the context `key` names, unless it was asked for last.
    /// Returns true when the request is to be sent to the thread.
    fn ask(&mut self, key: K) -> bool {
        if self.asked == Some(key) {
            return false;
        }
        self.asked = Some(key);
        self.held = true;
        self.unanswered += 1;
        true
    }

    /// Takes the thread's answer to a request: whether it made the context
    /// `key` names. Returns false when the answer is for a request sent
    /// before the context was let go, and does not count.
    fn answered(&mut self, key: K, made: bool) -> bool {
        self.unanswered = self.unanswered.saturating_sub(1);
        if self.stale > 0 {
            self.stale -= 1;
            return false;
        }
        if made {
            self.ready = Some(key);
        }
        true
    }

    /// Forgets the contexts asked for, so that the next request is sent
    /// again. The player picked FSR again after it failed.
    fn forget(&mut self) {
        self.asked = None;
        self.ready = None;
    }

    /// Lets the context go when the player has not chosen FSR and no camera
    /// draws with FSR or waits for its context. Returns true when the thread
    /// is to destroy the context it keeps.
    fn let_go(&mut self, chosen: bool, in_use: bool) -> bool {
        if chosen || in_use || !self.held {
            return false;
        }
        self.forget();
        self.held = false;
        self.stale = self.unanswered;
        true
    }

    /// Whether the context asked for last is made.
    fn is_ready(&self) -> bool {
        self.asked.is_some() && self.ready == self.asked
    }

    /// Whether `key` is the context asked for last, and it is made.
    fn ready_for(&self, key: K) -> bool {
        self.asked == Some(key) && self.ready == Some(key)
    }
}

/// What happens to FSR's context when the player leaves FSR (issue 1220),
/// followed without a GPU (`kjk sim probes --only "fsr context"`). Each
/// check starts from a context for one window size that the FSR thread
/// has made.
#[cfg(feature = "probes")]
pub fn release_probes() -> sim::probe::Checks {
    use sim::probe::check;
    /// The context the cameras ask for, and one for another window size.
    const KEY: u32 = 1;
    const OTHER: u32 = 2;
    let made = || {
        let mut contexts = Contexts::default();
        contexts.ask(KEY);
        contexts.answered(KEY, true);
        contexts
    };
    let left = || {
        let mut contexts = made();
        let released = contexts.let_go(false, false);
        (contexts, released)
    };
    vec![
        ("the context is let go when the player leaves FSR", {
            let (contexts, released) = left();
            check(
                released && !contexts.held && !contexts.is_ready(),
                format!("released {released}, {contexts:?}"),
            )
        }),
        (
            "the context is kept while FSR is chosen and no camera draws, as on a loading screen",
            {
                let mut contexts = made();
                let released = contexts.let_go(true, false);
                check(
                    !released && contexts.is_ready(),
                    format!("released {released}, {contexts:?}"),
                )
            },
        ),
        (
            "the context is kept while a camera still draws with FSR or waits for it",
            {
                let mut contexts = made();
                let released = contexts.let_go(false, true);
                check(
                    !released && contexts.is_ready(),
                    format!("released {released}, {contexts:?}"),
                )
            },
        ),
        (
            "a context is let go once, and none is let go before one is asked for",
            {
                let (mut contexts, _) = left();
                let again = contexts.let_go(false, false);
                let never = Contexts::<u32>::default().let_go(false, false);
                check(
                    !again && !never,
                    format!("again {again}, never asked {never}"),
                )
            },
        ),
        (
            "an answer to a request sent before the context was let go does not count",
            {
                let mut contexts = Contexts::default();
                contexts.ask(KEY);
                contexts.let_go(false, false);
                let counted = contexts.answered(KEY, false);
                let asked_again = contexts.ask(KEY);
                let early = contexts.is_ready();
                contexts.answered(KEY, true);
                check(
                    !counted && asked_again && !early && contexts.ready_for(KEY),
                    format!(
                        "counted {counted}, asked again {asked_again}, ready early {early}, {contexts:?}"
                    ),
                )
            },
        ),
        (
            "picking FSR again makes a new context, for any window size",
            {
                let (mut contexts, _) = left();
                let same = contexts.ask(KEY);
                contexts.answered(KEY, true);
                let other = contexts.ask(OTHER);
                contexts.answered(OTHER, true);
                check(
                    same && other && contexts.held && contexts.ready_for(OTHER),
                    format!("same {same}, other {other}, {contexts:?}"),
                )
            },
        ),
        (
            "picking FSR again after it failed asks once more without letting the context go",
            {
                let mut contexts = Contexts::default();
                contexts.ask(KEY);
                contexts.answered(KEY, false);
                contexts.forget();
                let asked_again = contexts.ask(KEY);
                check(
                    asked_again && contexts.held && contexts.stale == 0,
                    format!("asked again {asked_again}, {contexts:?}"),
                )
            },
        ),
    ]
}
