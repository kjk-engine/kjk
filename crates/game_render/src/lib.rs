//! `game_render`, kjk's rendering hub: the main material and its shaders
//! (`shaders`), the spawner of KOTOR's models, the scene's passes, the
//! weather and the fog, the particles, and the run of the game (`runtime`).
//! It sits above the game (`kjk_game`), which holds what is not rendering,
//! and below the programs' libraries (`kjk`, `kjk_studio`) and the
//! rendering systems in crates of their own (`game_effects`, `game_grass`,
//! docs/SYSTEM-CRATES.md). The game names nothing of it.

include!(concat!(env!("OUT_DIR"), "/spare_slots_scanned.rs"));

pub mod air_light;
pub mod atmosphere;
pub mod bake_swap;
mod blade_debug;
mod built_material;
pub mod cell_streamer;
pub mod creature_prints;
pub mod doorway_view;
pub mod effects_quality;
mod entity_cull;
pub mod extract_gates;
#[cfg(feature = "probes")]
mod first_pose_probes;
pub mod fitted_lights;
pub mod fog_beams;
pub mod fog_grid;
mod footprints;
pub mod fx_looks;
pub mod ground_canvas;
mod gui_scene_view;
mod hide_material;
pub mod lanes;
mod leaf_outline;
pub mod legacy_blend;
#[cfg(feature = "probes")]
pub mod m2_stream_probes;
#[cfg(feature = "probes")]
pub mod m3_stream_probes;
pub mod sand_maps;
pub mod shader_clock;
#[cfg(feature = "probes")]
pub use entity_cull::probes as entity_cull_probes;
#[cfg(feature = "probes")]
pub use first_pose_probes::probes as first_pose_probes;
#[cfg(feature = "probes")]
pub use lanes::stuck_probes;
#[cfg(feature = "probes")]
pub use legacy_blend::probes as legacy_blend_probes;
#[cfg(feature = "probes")]
pub use mesh_shapes::probes as mesh_shapes_probes;
pub mod gpu_particles;
pub mod hiz;
#[cfg(feature = "probes")]
pub use sky_box::probes as sky_box_probes;
mod long_spans;
#[cfg(feature = "disk-shaders")]
pub(crate) mod lookdev;
mod loose_sim;
mod made_view;
pub mod material;
mod menu_offers;
pub mod mesh_shapes;
pub mod motion_proxy;
mod near_cut;
pub mod own_fx;
mod parted_spawn;
mod prepass_material;
mod prepass_wait;
pub mod quad_list;
pub mod rain;
pub mod rain_fall;
pub mod rain_runoff;
pub mod rain_splashes;
pub mod ray_structures;
mod remote_view;
pub mod render_hub;
mod room_flat_light;
mod room_lods;
pub mod rt_direct;
pub mod rt_gi;
pub mod runtime;
pub mod saber_capsule;
pub mod shaders;
pub mod shadow_rays;
pub mod shadow_tiles;
pub mod shell;
mod skin_once;
mod sky_box;
pub mod sky_haze;
pub mod spawn;
pub mod split_light;
pub mod ssr;
mod ssr_soft;
mod substitute;
mod view_materials;
pub mod volumetrics;
pub mod vram_pressure;
pub mod warmup;
pub mod water_falls;
pub mod weather;
pub mod weather_air;
