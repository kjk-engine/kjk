//! The approved tests that read the game's library (`--features rig`),
//! built as one test binary. A file in this folder is built only when it is
//! declared here, which `cargo xtask publish-check` checks.

mod cell_streaming;
mod clouds;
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
mod built_materials;
mod net_cells;
mod replacement_models;
mod return_to_menu;
mod room_parts;
mod rock_materials;
mod sand_relief;
mod shared_models;
mod sky_files;
mod split_light;
mod studio_baselines;
mod sun_stencil;
mod swell_walk;
mod wall_shape_reference;
mod wall_shapes;
