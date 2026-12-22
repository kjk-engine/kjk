//! The names that the scene's views share with the rendering systems in
//! crates of their own (docs/SYSTEM-CRATES.md): the scene's cameras and the
//! set of the dump's asset counts. The views themselves stay private to
//! this crate.

use bevy::prelude::*;

/// The loading screen's camera: the views that place cameras leave it be.
#[derive(Component)]
pub struct OverlayCamera;

/// The scene's 3D cameras, not the loading screen's and not a pipeline
/// pre-warm's.
pub type SceneCamera = (
    With<Camera3d>,
    Without<OverlayCamera>,
    Without<crate::pipelines::PrewarmCamera>,
);

/// The count of the loaded assets in the dump (`count_assets`). A rendering
/// system outside this crate adds the count of its own materials to the
/// dump's `assets` after it, and before the console writes the dump
/// (`console::ConsoleQueue`).
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct AssetsCounted;

/// Adds `count` under `key` to the dump's `assets`, for a rendering system
/// that counts its own materials after `AssetsCounted`.
pub fn add_asset_count(facts: &mut console::DumpFacts, key: &str, count: usize) {
    if let Some(assets) = facts
        .0
        .get_mut("assets")
        .and_then(serde_json::Value::as_object_mut)
    {
        assets.insert(key.into(), count.into());
    }
}
