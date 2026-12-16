//! `game_render`, kjk's rendering hub: the main material and its shaders,
//! the spawner of KOTOR's models, the scene's passes, the weather, the
//! effects, and the run of the game (`runtime`). It sits above the game
//! (`kjk_game`), which holds what is not rendering, and below the programs'
//! libraries (`kjk`, `kjk_studio`) and the rendering systems in crates of
//! their own (docs/SYSTEM-CRATES.md). The game names nothing of it.

pub mod air_light;
pub mod atmosphere;
pub mod body_marks;
mod combat_fx;
/// The Classic mode's blaster exchange probes (`PARITY-FIXES.md`, R20).
#[cfg(feature = "probes")]
pub use combat_fx::exchange_shot_probes;
pub mod effects;
pub mod effects_quality;
mod entity_cull;
pub mod extract_gates;
pub mod fitted_lights;
pub mod fog_beams;
pub mod fog_grid;
mod force_view;
pub mod fx_looks;
pub mod glow_shell;
mod gui_scene_view;
pub mod holo_view;
mod legacy_blend;
#[cfg(feature = "probes")]
pub use entity_cull::probes as entity_cull_probes;
#[cfg(feature = "probes")]
pub use legacy_blend::probes as legacy_blend_probes;
#[cfg(feature = "disk-shaders")]
pub(crate) mod lookdev;
mod loose_sim;
mod made_view;
pub mod material;
mod menu_offers;
mod motion_proxy;
mod near_cut;
pub mod own_fx;
mod quad_list;
pub mod rain;
pub mod rain_fall;
pub mod rain_runoff;
pub mod rain_splashes;
mod room_flat_light;
pub mod rt_direct;
pub mod rt_gi;
pub mod sky_haze;
pub mod ssr;
pub mod volumetrics;
pub use severing::{bevy_mesh_odyssey, classify_bevy_mesh_side, classify_scoped_nodes};
pub mod ray_structures;
mod remote_view;
mod render_hub;
pub mod runtime;
pub mod saber_capsule;
mod saber_marks;
mod scene_fx;
mod script_glow_view;
mod sever_fx;
mod severing;
pub mod shaders;
pub mod shadow_tiles;
pub mod shell;
mod skin_once;
mod sky_box;
pub mod spawn;
mod stealth_view;
pub mod target_glow;
mod view_materials;
pub mod warmup;
pub mod weather;
pub mod weather_air;
