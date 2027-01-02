//! The approved tests that read the game's library (`--features rig`),
//! built as one test binary. A file in this folder is built only when it is
//! declared here, which `cargo xtask publish-check` checks.

mod built_materials;
mod cell_streaming;
mod clouds;
mod creature_glow;
mod dismemberment_cuts;
mod floor_pieces;
mod flora_files;
mod flora_rules;
mod grass_shapes;
mod ground_layers;
mod ground_materials;
mod ground_query;
mod light_files;
mod look_files;
mod net_cells;
mod replacement_models;
mod return_to_menu;
mod rock_materials;
mod room_parts;
mod sand_relief;
mod scripted_poses;
mod shared_models;
mod sky_files;
mod space_stage;
mod split_light;
mod studio_baselines;
mod sun_stencil;
mod swell_walk;
mod wall_shape_reference;
mod wall_shapes;
