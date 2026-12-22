//! `kjk::tone`, the curves between a stored (gamma-encoded) colour and
//! linear light. The roll-off's shader imports it, and so do the rendering
//! hub's main shader, its lighting module and the grass.

use crate::shader_checks::load_internal_asset;
use bevy::asset::uuid_handle;
use bevy::prelude::*;

const SHADER: Handle<Shader> = uuid_handle!("4b9d2e70-8a13-4c6f-b5d2-0e7a1f39c864");

/// Loads `kjk::tone`. Every plugin whose shader imports it calls this, so
/// the module is there whichever of those plugins an app adds.
pub fn load(app: &mut App) {
    load_internal_asset!(app, SHADER, "tone.wesl", crate::shader_checks::wesl);
}
