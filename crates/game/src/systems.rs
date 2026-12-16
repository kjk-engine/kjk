//! The rendering systems that live in crates of their own, above this one
//! (`crates/game_grass`, docs/BUILD.md). Only the programs (`kjk` and
//! `kjk-studio`) depend on them, so an edit in one compiles that crate and
//! the programs, not this crate or the programs' libraries. A program hands
//! its systems in once, before it builds an app (`install`). The scene's
//! plugin then adds each system's plugin to every app that draws a scene,
//! where the system's plugin used to be added by name.

use std::sync::OnceLock;

use bevy::prelude::*;

/// A rendering system in a crate of its own: its name, for the log, and
/// what adds it to an app (its plugin).
pub struct System {
    pub name: &'static str,
    pub add: fn(&mut App),
}

static INSTALLED: OnceLock<&'static [System]> = OnceLock::new();

/// The program's rendering systems, from now on. A second call changes
/// nothing: the systems a program has do not change while it runs.
pub fn install(systems: &'static [System]) {
    if INSTALLED.set(systems).is_err() {
        warn!(target: "systems", "the rendering systems were installed twice; the first list is kept");
    }
}

/// The rendering systems the program installed: none in a program or a
/// test that installed none.
pub fn installed() -> &'static [System] {
    INSTALLED.get().copied().unwrap_or(&[])
}

/// Adds every installed rendering system to `app` (`ScenePlugin`).
pub(crate) fn add(app: &mut App) {
    for system in installed() {
        debug!(target: "systems", name = system.name, "rendering system added");
        (system.add)(app);
    }
}
