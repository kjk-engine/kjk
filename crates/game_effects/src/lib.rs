//! The effects drawn over the scene and its characters, as one rendering
//! system (`SystemCrate`): the glow shells and the looks drawn over
//! characters (holograms, stealth, the target's glow), the fights' effects
//! (blaster and saber marks, the Force's), the laid-out effects of the
//! area, and the dismemberment's cuts. The program hands `SYSTEM` to its
//! library. Only the programs depend on this crate.

pub mod body_marks;
mod combat_fx;
mod explosion_fx;
mod explosion_sheets;
/// The Classic mode's blaster exchange probes (`PARITY-FIXES.md`, R20).
#[cfg(feature = "probes")]
pub use combat_fx::exchange_shot_probes;
mod force_view;
pub mod glow_shell;
pub mod holo_view;
pub use severing::{bevy_mesh_odyssey, classify_bevy_mesh_side, classify_scoped_nodes};
mod saber_marks;
mod scene_fx;
mod script_glow_view;
mod sever_fx;
mod severing;
mod stealth_view;
pub mod target_glow;

use bevy::prelude::*;
use kjk_game::systems::{ProbeGroup, SystemCrate};

pub const SYSTEM: SystemCrate = SystemCrate {
    name: "effects",
    plugin,
    shaders: &[
        crate::glow_shell::SHADER_FILE,
        crate::scene_fx::SHADER_FILE,
        crate::explosion_fx::VOLUME,
        crate::explosion_fx::WAVE,
        crate::explosion_fx::MINE,
    ],
    area_builders: &[],
    vertex_attributes: &[],
    probes: PROBES,
};

/// Adds the effects to an app. The effects of play (the fights', the
/// looks over characters and the cuts) come only with the play view.
fn plugin(app: &mut App) {
    app.add_plugins((
        crate::scene_fx::EffectsPlugin,
        crate::glow_shell::GlowShellPlugin,
    ));
    if app
        .world()
        .contains_resource::<kjk_game::play_view::PlayViewAdded>()
    {
        app.add_plugins((
            crate::combat_fx::CombatFxPlugin,
            crate::explosion_fx::ExplosionFxPlugin,
            crate::body_marks::BodyMarksPlugin,
            crate::force_view::ForceViewPlugin,
            crate::holo_view::HoloViewPlugin,
            crate::stealth_view::StealthViewPlugin,
            crate::severing::SeveringPlugin,
            crate::script_glow_view::ScriptGlowViewPlugin,
            crate::target_glow::TargetGlowPlugin,
        ));
    }
}

#[cfg(feature = "probes")]
const PROBES: &[ProbeGroup] = &[
    ("holograms", crate::glow_shell::hologram_probes),
    ("target glow", crate::target_glow::probes),
    ("bolt burns", crate::body_marks::probes),
    ("armour burns", crate::body_marks::armour_probes::probes),
];
#[cfg(not(feature = "probes"))]
const PROBES: &[ProbeGroup] = &[];
