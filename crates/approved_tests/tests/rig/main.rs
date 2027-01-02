//! The approved tests that read the game's library (`--features rig`),
//! built as one test binary. A file in this folder is built only when it is
//! declared here, which `cargo xtask publish-check` checks.

mod cell_streaming;
mod creature_glow;
mod dismemberment_cuts;
mod look_files;
mod net_cells;
mod replacement_models;
mod return_to_menu;
mod room_parts;
mod scripted_poses;
mod space_stage;
mod studio_baselines;
